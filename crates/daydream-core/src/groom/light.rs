//! How much hair lies between a point and the light, for every direction.
//!
//! Strands are splatted into a density grid. Each occupied cell marches along
//! fourteen directions, and the optical depths are reduced to a mean and a
//! direction. Lights without a shadow map and the sky read that at run time.

use glam::Vec3;
use rayon::prelude::*;

use super::field::Field;

const CELL: f32 = 0.006;
const STEPS: usize = 9;
/// Largest optical depth that can be stored.
pub const DEPTH: f32 = 12.0;

pub struct Volume {
    low: Vec3,
    dims: [usize; 3],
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
        let find = |p: Vec3| -> Option<usize> {
            let c = ((p - low) / CELL).floor();
            let ok = c.cmpge(Vec3::ZERO).all() && c.x < w as f32 && c.y < h as f32 && c.z < d as f32;
            ok.then(|| c.x as usize + w * (c.y as usize + h * c.z as usize))
        };
        let mut density = vec![0.0f32; w * h * d];
        for (k, line) in lines.chunks_exact(per).enumerate() {
            let width = extinction(k) / CELL.powi(3);
            for s in line.windows(2) {
                let long = s[0].distance(s[1]);
                let parts = (long / CELL).ceil().clamp(1.0, 8.0);
                for j in 0..parts as usize {
                    if let Some(i) = find(s[0].lerp(s[1], (j as f32 + 0.5) / parts)) {
                        density[i] += long / parts * width;
                    }
                }
            }
        }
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
                    let depth = march(center, *dir, &density, &find, head);
                    mean += depth / spots.len() as f32;
                    lean += *dir * (depth * 3.0 / spots.len() as f32);
                }
                *cell = [mean, lean.x, lean.y, lean.z];
            }
        });
        Self { low, dims, cells }
    }

    /// Mean and direction, blended between cells.
    pub fn at(&self, p: Vec3) -> [f32; 4] {
        let g = (p - self.low) / CELL - 0.5;
        let c = g.floor();
        let f = g - c;
        let [w, h, d] = self.dims;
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

fn march(from: Vec3, dir: Vec3, density: &[f32], find: &impl Fn(Vec3) -> Option<usize>, head: &Field) -> f32 {
    let (mut depth, mut reach, mut step) = (0.0, 0.5 * CELL, CELL);
    for _ in 0..STEPS {
        reach += step;
        let p = from + dir * reach;
        if let Some(i) = find(p) {
            depth += density[i] * step;
        }
        if head.distance(p) < -0.004 {
            return DEPTH;
        }
        if depth >= DEPTH {
            return DEPTH;
        }
        step *= 1.38;
    }
    depth
}

/// Four bytes per point: mean in 0..DEPTH, direction in -DEPTH..DEPTH.
pub fn pack(v: [f32; 4]) -> [u8; 4] {
    let whole = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    [whole(v[0] / DEPTH), whole(v[1] / DEPTH * 0.5 + 0.5), whole(v[2] / DEPTH * 0.5 + 0.5), whole(v[3] / DEPTH * 0.5 + 0.5)]
}
