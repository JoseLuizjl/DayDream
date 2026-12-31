//! Ray casting against the posed skin.

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::document::Configuration;
use crate::model::Model;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Ray {
    #[schemars(with = "[f32; 3]")]
    pub origin: Vec3,
    #[schemars(with = "[f32; 3]")]
    pub direction: Vec3,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Hit {
    pub position: Vec3,
    pub normal: Vec3,
    pub vertex: usize,
    pub distance: f32,
}

pub fn cast(model: &Model, configuration: Configuration, p: &[Vec3], ray: Ray) -> Option<Hit> {
    let dir = ray.direction.try_normalize()?;
    let mut best: Option<(f32, usize, f32, f32)> = None;
    for (i, t) in model.triangles.iter().enumerate() {
        if !model.is_skin(i) {
            continue;
        }
        let [a, b, c] = t.map(|v| p[v as usize]);
        let (e1, e2) = (b - a, c - a);
        let h = dir.cross(e2);
        let det = e1.dot(h);
        // Only surfaces facing the viewer can be grabbed.
        if det < 1e-12 {
            continue;
        }
        let s = ray.origin - a;
        let u = s.dot(h);
        if u < 0.0 || u > det {
            continue;
        }
        let q = s.cross(e1);
        let v = dir.dot(q);
        if v < 0.0 || u + v > det {
            continue;
        }
        let d = e2.dot(q) / det;
        if d > 0.0 && best.is_none_or(|b| d < b.0) && visible(model, configuration, t) {
            best = Some((d, i, u / det, v / det));
        }
    }
    let (distance, i, u, v) = best?;
    let t = model.triangles[i].map(usize::from);
    let normal = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).normalize_or(Vec3::Z);
    let w = [1.0 - u - v, u, v];
    let nearest = (0..3).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
    Some(Hit { position: ray.origin + dir * distance, normal, vertex: t[nearest], distance })
}

fn visible(model: &Model, configuration: Configuration, t: &[u16; 3]) -> bool {
    t.iter().any(|v| inside(configuration, model.positions[*v as usize]))
}

/// The template-space cuts of `tools/assets/topology.py`.
pub fn inside(configuration: Configuration, p: Vec3) -> bool {
    match configuration {
        Configuration::Head => (p.y - 0.176) - 0.17 * (0.06 - p.z) > 0.0,
        Configuration::HeadNeck => {
            let flare = (p.x.abs() - 0.045).max(0.0);
            (p.y - 0.130) - 0.30 * (0.045 - p.z) - 0.35 * flare > 0.0
        }
        Configuration::HeadShoulders => true,
    }
}
