//! How much hair lies between a point and the light, for every direction.
//!
//! Strands are splatted into a density grid. Each occupied cell marches along
//! fourteen directions, and the optical depths are reduced to a mean and a
//! direction. Lights without a shadow map and the sky read that at run time.

use glam::{Vec3, Vec4};
use rayon::prelude::*;

use super::field::Field;
use crate::model::Model;

const CELL: f32 = 0.006;
const STEPS: usize = 9;
/// Distance to the skin from which the head blocks light.
const INSIDE: f32 = -0.004;
/// Largest optical depth that can be stored.
pub const DEPTH: f32 = 12.0;

struct Grid {
    low: Vec3,
    dims: [usize; 3],
    density: Vec<f32>,
    /// Cells inside the head.
    solid: Vec<bool>,
}

impl Grid {
    fn find(&self, p: Vec3) -> Option<usize> {
        let [w, h, d] = self.dims;
        let c = ((p - self.low) / CELL).floor();
        let ok = c.cmpge(Vec3::ZERO).all() && c.x < w as f32 && c.y < h as f32 && c.z < d as f32;
        ok.then(|| c.x as usize + w * (c.y as usize + h * c.z as usize))
    }

    /// Half the resolution, each cell the mean of the eight below it.
    fn halved(&self) -> Self {
        let dims = self.dims.map(|d| d.div_ceil(2));
        let mut density = vec![0.0; dims.iter().product()];
        for (i, v) in self.density.iter().enumerate() {
            let (x, y, z) = (i % self.dims[0], i / self.dims[0] % self.dims[1], i / (self.dims[0] * self.dims[1]));
            density[x / 2 + dims[0] * (y / 2 + dims[1] * (z / 2))] += v / 8.0;
        }
        Self { low: self.low, dims, density, solid: Vec::new() }
    }

    /// Density blended between cells of the given size.
    fn smooth(&self, p: Vec3, cell: f32) -> f32 {
        let g = (p - self.low) / cell - 0.5;
        let c = g.floor();
        let f = g - c;
        let [w, h, d] = self.dims;
        let mut out = 0.0;
        for k in 0..8 {
            let o = Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
            let q = c + o;
            if q.cmpge(Vec3::ZERO).all() && q.x < w as f32 && q.y < h as f32 && q.z < d as f32 {
                let share = (o * f + (1.0 - o) * (1.0 - f)).to_array().iter().product::<f32>();
                out += share * self.density[q.x as usize + w * (q.y as usize + h * q.z as usize)];
            }
        }
        out
    }

    /// Optical depth towards `dir`, where the head blocks everything.
    fn march(&self, from: Vec3, dir: Vec3, head: &Field) -> f32 {
        let (mut depth, mut reach, mut step) = (0.0, 0.5 * CELL, CELL);
        for _ in 0..STEPS {
            reach += step;
            let p = from + dir * reach;
            let solid = match self.find(p) {
                Some(i) => {
                    depth += self.density[i] * step;
                    self.solid[i]
                }
                None => head.distance(p) < INSIDE,
            };
            if solid || depth >= DEPTH {
                return DEPTH;
            }
            step *= 1.38;
        }
        depth
    }
}

pub struct Volume {
    grid: Grid,
    /// Mean optical depth and its direction, or a negative mean where unknown.
    cells: Vec<[f32; 4]>,
}

fn directions() -> [Vec3; 14] {
    let d = 1.0 / 3f32.sqrt();
    std::array::from_fn(|k| match k {
        0..6 => {
            let mut v = Vec3::ZERO;
            v[k / 2] = if k % 2 == 0 { 1.0 } else { -1.0 };
            v
        }
        _ => {
            let bit = |b: usize| if (k - 6) >> b & 1 == 1 { d } else { -d };
            Vec3::new(bit(0), bit(1), bit(2))
        }
    })
}

impl Volume {
    /// `extinction` is the blocking width of a drawn strand in meters.
    pub fn new(lines: &[Vec3], per: usize, extinction: impl Fn(usize) -> f32, head: &Field) -> Self {
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for p in lines {
            low = low.min(*p);
            high = high.max(*p);
        }
        low -= 2.0 * CELL;
        let dims = ((high + 2.0 * CELL - low) / CELL).ceil().to_array().map(|d| (d.max(0.0) as usize + 1).min(256));
        let [w, h, d] = dims;
        let center = |i: usize| low + (Vec3::new((i % w) as f32, (i / w % h) as f32, (i / (w * h)) as f32) + 0.5) * CELL;
        let solid = (0..w * h * d).into_par_iter().map(|i| head.distance(center(i)) < INSIDE).collect();
        let mut grid = Grid { low, dims, density: vec![0.0; w * h * d], solid };
        for (k, line) in lines.chunks_exact(per).enumerate() {
            let width = extinction(k) / CELL.powi(3);
            for s in line.windows(2) {
                let long = s[0].distance(s[1]);
                let parts = (long / CELL).ceil().clamp(1.0, 8.0);
                for j in 0..parts as usize {
                    if let Some(i) = grid.find(s[0].lerp(s[1], (j as f32 + 0.5) / parts)) {
                        grid.density[i] += long / parts * width;
                    }
                }
            }
        }
        let density = &grid.density;
        let spots = directions();
        let mut cells = vec![[-1.0f32; 4]; w * h * d];
        cells.par_chunks_exact_mut(w).enumerate().for_each(|(row, out)| {
            let (y, z) = (row % h, row / h);
            for (x, cell) in out.iter_mut().enumerate() {
                let i = x + w * row;
                let beside = [(x, 1, w), (y, w, h), (z, w * h, d)];
                let filled = density[i] > 0.0
                    || beside
                        .iter()
                        .any(|(at, stride, size)| (*at > 0 && density[i - stride] > 0.0) || (*at + 1 < *size && density[i + stride] > 0.0));
                if !filled {
                    continue;
                }
                let center = low + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * CELL;
                let (mut mean, mut lean) = (0.0, Vec3::ZERO);
                for dir in &spots {
                    let depth = grid.march(center, *dir, head);
                    mean += depth / spots.len() as f32;
                    lean += *dir * (depth * 3.0 / spots.len() as f32);
                }
                *cell = [mean, lean.x, lean.y, lean.z];
            }
        });
        Self { grid, cells }
    }

    /// Mean and direction, blended between cells.
    pub fn at(&self, p: Vec3) -> [f32; 4] {
        let g = (p - self.grid.low) / CELL - 0.5;
        let c = g.floor();
        let f = g - c;
        let [w, h, d] = self.grid.dims;
        let (mut out, mut total) = ([0.0f32; 4], 0.0);
        for k in 0..8 {
            let o = Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
            let q = c + o;
            if q.cmplt(Vec3::ZERO).any() || q.x >= w as f32 || q.y >= h as f32 || q.z >= d as f32 {
                continue;
            }
            let cell = &self.cells[q.x as usize + w * (q.y as usize + h * q.z as usize)];
            if cell[0] >= 0.0 {
                let share = (o * f + (1.0 - o) * (1.0 - f)).to_array().iter().product::<f32>() + 1e-5;
                total += share;
                out.iter_mut().zip(cell).for_each(|(a, b)| *a += b * share);
            }
        }
        if total > 0.0 { out.map(|v| v / total) } else { [0.0; 4] }
    }
}

/// Four bytes per point: mean in 0..DEPTH, direction in -DEPTH..DEPTH.
pub fn pack(v: [f32; 4]) -> [u8; 4] {
    let whole = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    [whole(v[0] / DEPTH), whole(v[1] / DEPTH * 0.5 + 0.5), whole(v[2] / DEPTH * 0.5 + 0.5), whole(v[3] / DEPTH * 0.5 + 0.5)]
}

/// Hairs crossed per drawn strand; `shaders/hair.ts` has the same.
const CROSSING: f32 = 1.6;
const LEVELS: usize = 5;
const SKY: usize = 48;

/// How much light of each direction gets through the hair to the skin, per
/// vertex: the mean and a direction, as [`cover`] packs them. Directions below
/// the surface are left out because shading by the normal accounts for them.
pub fn shade(volume: &Volume, model: &Model) -> Vec<[u8; 4]> {
    let mut levels = vec![Grid { low: volume.grid.low, dims: volume.grid.dims, density: volume.grid.density.clone(), solid: Vec::new() }];
    while levels.len() < LEVELS {
        levels.push(levels[levels.len() - 1].halved());
    }
    let spots: [Vec3; SKY] = std::array::from_fn(|k| {
        let y = 1.0 - (2 * k + 1) as f32 / SKY as f32;
        let a = k as f32 * 2.399_963;
        let r = (1.0 - y * y).sqrt();
        Vec3::new(r * a.cos(), y, r * a.sin())
    });
    let field = model.skin_field();
    let (low, high) = (levels[0].low, levels[0].low + Vec3::from_array(levels[0].dims.map(|d| d as f32)) * CELL);
    let through = |from: Vec3, dir: Vec3| {
        let (a, b) = ((low - from) / dir, (high - from) / dir);
        if a.max(b).min_element() < a.min(b).max_element().max(0.0) {
            return 1.0;
        }
        let (mut depth, mut reach, mut step) = (0.0, 0.25 * CELL, CELL);
        for _ in 0..STEPS {
            let level = ((step / CELL).log2().round() as usize).min(LEVELS - 1);
            depth += levels[level].smooth(from + dir * (reach + 0.5 * step), CELL * (1 << level) as f32) * step;
            reach += step;
            step *= 1.38;
        }
        (-CROSSING * depth).exp()
    };
    let mut open: Vec<Vec4> = model
        .positions
        .par_iter()
        .map(|p| {
            let normal = field.sample(*p).1;
            let (mut sum, mut lean, mut out, mut total) = (0.0, Vec3::ZERO, Vec3::ZERO, 0f32);
            for d in spots.iter().filter(|d| d.dot(normal) > 0.05) {
                let t = through(*p, *d);
                sum += t;
                lean += *d * t;
                out += *d;
                total += 1.0;
            }
            let mean = sum / total.max(1.0);
            ((lean - out * mean) * (3.0 / SKY as f32)).extend(mean)
        })
        .collect();
    for _ in 0..2 {
        open = (0..open.len())
            .into_par_iter()
            .map(|v| {
                let around = model.neighbors(v);
                let mean = around.iter().map(|n| open[*n as usize]).sum::<Vec4>() / around.len().max(1) as f32;
                if around.is_empty() { open[v] } else { open[v].lerp(mean, 0.6) }
            })
            .collect();
    }
    open.into_iter().map(|v| cover(v.w, v.truncate())).collect()
}

/// Mean in 0..1 and direction in -2..2.
fn cover(mean: f32, lean: Vec3) -> [u8; 4] {
    let whole = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    [whole(mean), whole(lean.x * 0.25 + 0.5), whole(lean.y * 0.25 + 0.5), whole(lean.z * 0.25 + 0.5)]
}
