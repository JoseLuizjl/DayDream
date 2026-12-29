//! Turns a document into geometry.

use std::sync::Arc;

use glam::{Quat, Vec3};
use rayon::prelude::*;

use crate::document::Document;
use crate::expression::dense_weights;
use crate::model::{Model, smoothstep};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Eye {
    pub center: Vec3,
    pub radius: f32,
}

#[derive(Default)]
pub struct Evaluator {
    components: Option<Arc<Vec<f32>>>,
    identity: Vec<Vec3>,
    pub rest: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub eyes: [Eye; 2],
    pub weights: Vec<f32>,
    pub posed: Vec<Vec3>,
}

impl Evaluator {
    /// Recompute everything the document affects.
    pub fn update(&mut self, model: &Model, doc: &Document) {
        self.update_rest(model, doc);
        self.update_pose(model, doc);
    }

    pub fn update_rest(&mut self, model: &Model, doc: &Document) {
        if self.components.as_ref() != Some(&doc.identity.components) {
            self.identity = identity_shape(model, &doc.identity.components);
            self.components = Some(doc.identity.components.clone());
        }
        self.rest.clone_from(&self.identity);
        shape_layer(model, doc, &mut self.rest);
        let amount = doc.sculpt.amount();
        if amount != 0.0 {
            let delta = &doc.sculpt.delta;
            self.rest.iter_mut().zip(delta.iter()).for_each(|(p, d)| *p += *d * amount);
            carry_eyes(model, delta, amount, &mut self.rest);
        }
        self.eyes = [0, 1].map(|k| measure_eye(model, &self.rest, k));
        guard_lids(model, &self.eyes, [0.0; 2], &mut self.rest);
        vertex_normals(&self.rest, &model.triangles, &mut self.normals);
    }

    pub fn update_pose(&mut self, model: &Model, doc: &Document) {
        self.weights = dense_weights(model, &doc.expression);
        self.posed.clone_from(&self.rest);
        for (k, w) in self.weights.iter().enumerate().filter(|(_, w)| **w != 0.0) {
            for (v, d) in model.expressions.shape(k) {
                self.posed[v] += d * *w;
            }
        }
        let closed = ["eyes_closed_l", "eyes_closed_r"].map(|n| model.expression(n).map_or(0.0, |k| self.weights[k]));
        guard_lids(model, &self.eyes, closed, &mut self.posed);
        let spin = gaze_rotation(doc.expression.gaze);
        for (t, part) in model.triangles.iter().zip(&model.triangle_part) {
            let eye = match part {
                2 | 4 => 0,
                3 | 5 => 1,
                _ => continue,
            };
            for v in t.map(usize::from) {
                let c = self.eyes[eye].center;
                self.posed[v] = c + spin * (self.rest[v] - c);
            }
        }
    }

    pub fn posed_normals(&self, model: &Model) -> Vec<Vec3> {
        let mut out = Vec::new();
        vertex_normals(&self.posed, &model.triangles, &mut out);
        out
    }
}

pub fn gaze_rotation([yaw, pitch]: [f32; 2]) -> Quat {
    Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-pitch.to_radians())
}

fn identity_shape(model: &Model, components: &[f32]) -> Vec<Vec3> {
    const CHUNK: usize = 1024;
    let n = model.vertex_count();
    let mut out = model.positions.clone();
    let active: Vec<_> = components
        .iter()
        .zip(&model.identity_scale)
        .enumerate()
        .filter(|(_, (c, _))| **c != 0.0)
        .map(|(k, (c, s))| (k * n * 3, c * s))
        .collect();
    out.par_chunks_mut(CHUNK).enumerate().for_each(|(block, chunk)| {
        for (base, gain) in &active {
            let from = base + block * CHUNK * 3;
            let row = &model.identity_basis[from..from + chunk.len() * 3];
            for (p, d) in chunk.iter_mut().zip(row.chunks_exact(3)) {
                *p += Vec3::new(d[0] as f32, d[1] as f32, d[2] as f32) * *gain;
            }
        }
    });
    out
}

/// Named parameters and rig handle offsets.
fn shape_layer(model: &Model, doc: &Document, out: &mut [Vec3]) {
    for (k, info) in model.parameter_info.iter().enumerate() {
        let Some([left, right]) = doc.identity.parameters.get(&info.id) else { continue };
        for (v, d) in model.parameters.shape(k) {
            let s = model.left_share[v];
            out[v] += d * (left * s + right * (1.0 - s));
        }
    }
    for h in &model.handles {
        let Some(offset) = doc.identity.handles.get(&h.info.id) else { continue };
        for (v, w) in &h.field {
            out[*v as usize] += *offset * *w;
        }
    }
}

/// Eyeballs translate with the sculpted skin around them.
fn carry_eyes(model: &Model, delta: &[Vec3], amount: f32, out: &mut [Vec3]) {
    let Ok(socket) = model.region("eye_sockets") else { return };
    let mut sum = [(Vec3::ZERO, 0.0f32); 2];
    for (v, d) in delta.iter().enumerate().filter(|(v, _)| model.region[*v] == socket) {
        let side = usize::from(model.positions[v].x < 0.0);
        sum[side].0 += *d;
        sum[side].1 += 1.0;
    }
    let shift = sum.map(|(s, n)| if n > 0.0 { s / n * amount } else { Vec3::ZERO });
    for (v, eye) in eye_vertices(model) {
        out[v] += shift[eye];
    }
}

fn eye_vertices(model: &Model) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut seen = vec![false; model.vertex_count()];
    model
        .triangles
        .iter()
        .zip(&model.triangle_part)
        .filter_map(|(t, part)| match part {
            2 | 4 => Some((t, 0)),
            3 | 5 => Some((t, 1)),
            _ => None,
        })
        .flat_map(|(t, eye)| t.map(|v| (v as usize, eye)))
        .filter(move |(v, _)| !std::mem::replace(&mut seen[*v], true))
}

fn measure_eye(model: &Model, p: &[Vec3], eye: usize) -> Eye {
    let ids: Vec<_> = eye_vertices(model).filter(|(_, e)| *e == eye).map(|(v, _)| v).collect();
    let mean = |q: &[Vec3]| ids.iter().map(|v| q[*v]).sum::<Vec3>() / ids.len() as f32;
    let spread = |q: &[Vec3], c: Vec3| ids.iter().map(|v| q[*v].distance(c)).sum::<f32>() / ids.len() as f32;
    let (now, was) = (mean(p), mean(&model.positions));
    let scale = spread(p, now) / spread(&model.positions, was);
    Eye { center: now + (model.eye_center[eye] - was) * scale, radius: TEMPLATE_EYE_RADIUS * scale }
}

/// Mean scleral radius of the template eyeballs in meters.
pub const TEMPLATE_EYE_RADIUS: f32 = 0.0145;

/// Extra clearance over the cornea, reached only while the lid closes.
/// `src/viewport/shaders/deform.ts` and `src/viewport/follower.ts` follow the
/// same rule.
fn guard_lids(model: &Model, eyes: &[Eye; 2], closed: [f32; 2], p: &mut [Vec3]) {
    for g in &model.lids {
        let eye = &eyes[g.eye];
        let d = p[g.vertex] - eye.center;
        let len = d.length().max(1e-6);
        let bulge = 0.105 * smoothstep(0.90, 0.985, d.z / len) * smoothstep(0.0, 0.3, closed[g.eye]);
        let min = eye.radius * (g.ratio + bulge);
        if len < min {
            p[g.vertex] = eye.center + d * (min / len);
        }
    }
}

pub fn vertex_normals(p: &[Vec3], triangles: &[[u16; 3]], out: &mut Vec<Vec3>) {
    out.clear();
    out.resize(p.len(), Vec3::ZERO);
    for t in triangles {
        let [a, b, c] = t.map(usize::from);
        let n = (p[b] - p[a]).cross(p[c] - p[a]);
        out[a] += n;
        out[b] += n;
        out[c] += n;
    }
    out.iter_mut().for_each(|n| *n = n.normalize_or(Vec3::Z));
}
