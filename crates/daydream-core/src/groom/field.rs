//! Signed distance to the skin on a grid, for hair collisions and growth.

use glam::Vec3;
use rayon::prelude::*;

use crate::model::Model;

const CELL: f32 = 0.006;
const MARGIN: f32 = 0.05;
/// Farther away than this the nearest vertex is exact enough.
const CLOSE: f32 = 0.024;
/// Distance reported outside the grid.
const FAR: f32 = 1.0;

pub struct Field {
    low: Vec3,
    dims: [usize; 3],
    value: Vec<f32>,
}

/// Skin vertices that face outwards.
pub fn exterior(model: &Model) -> Vec<u16> {
    let inner = ["mouth_sock", "eye_sockets"].map(|r| model.region(r).unwrap_or(u8::MAX));
    let mut seen = vec![false; model.vertex_count()];
    for (_, t) in model.triangles.iter().enumerate().filter(|(k, _)| model.is_skin(*k)) {
        t.iter().for_each(|v| seen[*v as usize] = true);
    }
    (0..model.vertex_count() as u16).filter(|v| seen[*v as usize] && !inner.contains(&model.region[*v as usize])).collect()
}

/// Skin triangles listed by the vertices they touch.
struct Fans {
    faces: Vec<[u16; 3]>,
    start: Vec<u32>,
    around: Vec<u32>,
    /// Vertex normals weighted by angle, which always tell inside from outside.
    normal: Vec<Vec3>,
}

impl Fans {
    fn new(model: &Model, p: &[Vec3], skin: &[u16]) -> Self {
        let mut outer = vec![false; p.len()];
        skin.iter().for_each(|v| outer[*v as usize] = true);
        let all = model.triangles.iter().enumerate();
        let faces: Vec<[u16; 3]> =
            all.filter(|(k, t)| model.is_skin(*k) && t.iter().all(|v| outer[*v as usize])).map(|(_, t)| *t).collect();
        let mut start = vec![0u32; p.len() + 1];
        faces.iter().flatten().for_each(|v| start[*v as usize + 1] += 1);
        (0..p.len()).for_each(|v| start[v + 1] += start[v]);
        let mut fill = start.clone();
        let mut around = vec![0u32; faces.len() * 3];
        let mut normal = vec![Vec3::ZERO; p.len()];
        for (k, t) in faces.iter().enumerate() {
            let q = t.map(|v| p[v as usize]);
            let up = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero();
            for i in 0..3 {
                let v = t[i] as usize;
                around[fill[v] as usize] = k as u32;
                fill[v] += 1;
                let (a, b) = ((q[(i + 1) % 3] - q[i]).normalize_or_zero(), (q[(i + 2) % 3] - q[i]).normalize_or_zero());
                normal[v] += up * a.dot(b).clamp(-1.0, 1.0).acos();
            }
        }
        Self { faces, start, around, normal }
    }

    /// Signed distance to the triangles around one vertex.
    fn distance(&self, p: &[Vec3], v: u16, q: Vec3) -> f32 {
        let (mut best, mut out) = (f32::MAX, FAR);
        for k in &self.around[self.start[v as usize] as usize..self.start[v as usize + 1] as usize] {
            let t = self.faces[*k as usize].map(usize::from);
            let w = closest(q, t.map(|v| p[v]));
            let offset = q - (p[t[0]] * w[0] + p[t[1]] * w[1] + p[t[2]] * w[2]);
            let far = offset.length_squared();
            if far < best {
                best = far;
                out = far.sqrt().copysign(offset.dot(self.normal[t[0]] * w[0] + self.normal[t[1]] * w[1] + self.normal[t[2]] * w[2]));
            }
        }
        out
    }
}

/// Weights of the point of a triangle that is closest to `q`, after Ericson,
/// "Real-Time Collision Detection", 5.1.5.
fn closest(q: Vec3, [a, b, c]: [Vec3; 3]) -> [f32; 3] {
    let (ab, ac, aq) = (b - a, c - a, q - a);
    let (d1, d2) = (ab.dot(aq), ac.dot(aq));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bq = q - b;
    let (d3, d4) = (ab.dot(bq), ac.dot(bq));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let cq = q - c;
    let (d5, d6) = (ab.dot(cq), ac.dot(cq));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let t = d1 / (d1 - d3).max(1e-20);
        return [1.0 - t, t, 0.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let t = d2 / (d2 - d6).max(1e-20);
        return [1.0 - t, 0.0, t];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 >= d3 && d5 >= d6 {
        let t = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-20);
        return [0.0, 1.0 - t, t];
    }
    let total = (va + vb + vc).max(1e-20);
    [va / total, vb / total, vc / total]
}

impl Field {
    /// Every cell finds its nearest vertex by passing candidates between
    /// neighbours, then measures the triangles around that vertex.
    pub fn new(model: &Model, p: &[Vec3]) -> Self {
        let skin = exterior(model);
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for v in &skin {
            low = low.min(p[*v as usize]);
            high = high.max(p[*v as usize]);
        }
        low -= MARGIN;
        let dims = ((high + MARGIN - low) / CELL).ceil().to_array().map(|d| d as usize + 1);
        let [w, h, d] = dims;
        let at = |x: usize, y: usize, z: usize| low + Vec3::new(x as f32, y as f32, z as f32) * CELL;
        let index = |x: usize, y: usize, z: usize| x + w * (y + h * z);
        let mut near = vec![u16::MAX; w * h * d];
        let mut best = vec![f32::MAX; w * h * d];
        for v in &skin {
            let q = p[*v as usize];
            let c = ((q - low) / CELL).floor().as_uvec3().to_array().map(|c| c as usize);
            for k in 0..8 {
                let [x, y, z] = [c[0] + (k & 1), c[1] + (k >> 1 & 1), c[2] + (k >> 2)];
                let (i, far) = (index(x, y, z), at(x, y, z).distance_squared(q));
                if far < best[i] {
                    (best[i], near[i]) = (far, *v);
                }
            }
        }
        for round in 0..4 {
            let back = round % 2 == 1;
            for kz in 0..d {
                for ky in 0..h {
                    for kx in 0..w {
                        let [x, y, z] = if back { [w - 1 - kx, h - 1 - ky, d - 1 - kz] } else { [kx, ky, kz] };
                        let i = index(x, y, z);
                        let q = at(x, y, z);
                        for (edge, stride) in [(x, 1), (y, w), (z, w * h)] {
                            let limit = if stride == 1 {
                                w
                            } else if stride == w {
                                h
                            } else {
                                d
                            };
                            let from = match (back, edge) {
                                (false, 0) => continue,
                                (true, e) if e + 1 == limit => continue,
                                (false, _) => near[i - stride],
                                (true, _) => near[i + stride],
                            };
                            if from != u16::MAX && from != near[i] {
                                let far = q.distance_squared(p[from as usize]);
                                if far < best[i] {
                                    (best[i], near[i]) = (far, from);
                                }
                            }
                        }
                    }
                }
            }
        }
        let fans = Fans::new(model, p, &skin);
        let mut value = vec![FAR; w * h * d];
        value.par_chunks_exact_mut(w).enumerate().for_each(|(row, line)| {
            for (x, value) in line.iter_mut().enumerate() {
                let (i, q) = (x + w * row, at(x, row % h, row / h));
                let v = near[i];
                *value = if best[i] < CLOSE * CLOSE {
                    fans.distance(p, v, q)
                } else {
                    best[i].sqrt().copysign((q - p[v as usize]).dot(fans.normal[v as usize]))
                };
            }
        });
        Self { low, dims, value }
    }

    /// Values at the corners of a cell and the position inside it.
    fn cell(&self, q: Vec3) -> Option<([f32; 8], Vec3)> {
        let g = (q - self.low) / CELL;
        let c = g.floor();
        let [w, h, d] = self.dims;
        let limit = Vec3::new(w as f32, h as f32, d as f32) - 2.0;
        if !(c.cmpge(Vec3::ZERO).all() && c.cmple(limit).all()) {
            return None;
        }
        let i = c.x as usize + w * (c.y as usize + h * c.z as usize);
        Some((std::array::from_fn(|k| self.value[i + (k & 1) + w * (k >> 1 & 1) + w * h * (k >> 2)]), g - c))
    }

    /// Distance to the skin, negative inside.
    pub fn distance(&self, q: Vec3) -> f32 {
        let Some((v, f)) = self.cell(q) else {
            return FAR;
        };
        let row = |i: usize| v[i] + (v[i + 1] - v[i]) * f.x;
        let sheet = |i: usize| row(i) + (row(i + 2) - row(i)) * f.y;
        sheet(0) + (sheet(4) - sheet(0)) * f.z
    }

    /// Distance and the direction away from the skin.
    pub fn sample(&self, q: Vec3) -> (f32, Vec3) {
        let Some((v, f)) = self.cell(q) else {
            return (FAR, Vec3::Y);
        };
        let (mut value, mut slope) = (0.0, Vec3::ZERO);
        for (k, v) in v.iter().enumerate() {
            let side = |a: usize, f: f32| {
                if k >> a & 1 == 1 { (f, 1.0) } else { (1.0 - f, -1.0) }
            };
            let ((x, dx), (y, dy), (z, dz)) = (side(0, f.x), side(1, f.y), side(2, f.z));
            value += v * x * y * z;
            slope += Vec3::new(dx * y * z, x * dy * z, x * y * dz) * *v;
        }
        (value, slope.normalize_or(Vec3::Y))
    }

    /// Move a point out until it is at least `gap` from the skin.
    pub fn clear(&self, q: Vec3, gap: f32) -> Vec3 {
        if self.distance(q) >= gap {
            return q;
        }
        let mut q = q;
        for _ in 0..8 {
            let (d, n) = self.sample(q);
            if d >= gap {
                break;
            }
            q += n * (gap - d).min(0.02);
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_point_covers_faces_edges_and_corners() {
        let t = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let at = |x: f32, y: f32| {
            let w = closest(Vec3::new(x, y, 0.5), t);
            t[0] * w[0] + t[1] * w[1] + t[2] * w[2]
        };
        assert!(at(0.2, 0.3).distance(Vec3::new(0.2, 0.3, 0.0)) < 1e-6);
        assert!(at(0.4, -2.0).distance(Vec3::new(0.4, 0.0, 0.0)) < 1e-6);
        assert!(at(1.0, 1.0).distance(Vec3::new(0.5, 0.5, 0.0)) < 1e-6);
        assert!(at(-1.0, -1.0).distance(Vec3::ZERO) < 1e-6);
        assert!(at(3.0, -1.0).distance(Vec3::X) < 1e-6);
    }
}
