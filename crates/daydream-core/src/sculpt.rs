//! Brushes that edit the sculpt layer.
//!
//! Brushes displace a smooth field on top of the identity instead of editing
//! positions, so pores, lid creases and lip borders keep their shape.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result, check_range};
use crate::model::Model;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Drag the surface.
    Grab,
    /// Gather the surface towards the brush center; negative strength spreads it.
    Pinch,
    /// Push the surface outwards; negative strength deflates it.
    Inflate,
    /// Relax the surface and the sculpted displacement.
    Smooth,
    /// Fade the sculpt back to the unsculpted shape.
    Restore,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Brush {
    pub tool: Tool,
    /// Radius in millimeters.
    pub radius: f32,
    /// Strength from 0 to 1. Pinch and inflate accept negative values.
    pub strength: f32,
    /// Mirror the edit across the face.
    #[serde(default = "yes")]
    pub symmetric: bool,
    /// Falloff shape from 0 (broad plateau) to 1 (sharp point).
    #[serde(default = "half")]
    pub hardness: f32,
}

fn yes() -> bool {
    true
}
fn half() -> f32 {
    0.5
}

pub const RADIUS_MM: (f32, f32) = (2.0, 90.0);

impl Brush {
    pub fn validate(&self) -> Result<()> {
        check_range("radius", self.radius, RADIUS_MM.0, RADIUS_MM.1)?;
        let signed = matches!(self.tool, Tool::Pinch | Tool::Inflate);
        check_range("strength", self.strength, if signed { -1.0 } else { 0.0 }, 1.0)?;
        check_range("hardness", self.hardness, 0.0, 1.0)?;
        Ok(())
    }
}

/// The surface a brush works on.
pub struct Surface<'a> {
    pub model: &'a Model,
    pub rest: &'a [Vec3],
    pub posed: &'a [Vec3],
    pub normals: &'a [Vec3],
}

#[derive(Debug, Clone, Default)]
pub struct Footprint {
    pub center: Vec3,
    pub normal: Vec3,
    pub vertices: Vec<(usize, f32)>,
}

impl Surface<'_> {
    /// Vertices within the brush, weighted by a smooth falloff. Distance also
    /// has to be reachable along the surface, so the lower lip stays put while
    /// the upper one is dragged.
    pub fn footprint(&self, seed: usize, center: Vec3, brush: &Brush) -> Footprint {
        let radius = brush.radius * 1e-3;
        let reach = radius * 1.35;
        let mut dist = std::collections::HashMap::new();
        let mut heap = BinaryHeap::new();
        dist.insert(seed, 0.0f32);
        heap.push((Reverse(0u32), seed));
        let power = 1.0 + 2.0 * brush.hardness;
        let mut vertices = Vec::new();
        while let Some((Reverse(bits), v)) = heap.pop() {
            let along = f32::from_bits(bits);
            if along > dist[&v] {
                continue;
            }
            let r = self.posed[v].distance(center) / radius;
            if r < 1.0 && self.model.sculpt_limit[v] > 0.0 {
                vertices.push((v, (1.0 - r * r).powf(power)));
            }
            for n in self.model.neighbors(v).iter().map(|n| *n as usize) {
                let next = along + self.posed[v].distance(self.posed[n]);
                if next < reach && dist.get(&n).is_none_or(|d| next < *d) {
                    dist.insert(n, next);
                    heap.push((Reverse(next.to_bits()), n));
                }
            }
        }
        vertices.sort_unstable_by_key(|(v, _)| *v);
        Footprint { center, normal: self.normals[seed], vertices }
    }

    /// The footprint and, when symmetric, its mirror image.
    pub fn footprints(&self, seed: usize, center: Vec3, brush: &Brush) -> Vec<Footprint> {
        let mut out = vec![self.footprint(seed, center, brush)];
        if brush.symmetric {
            let twin = self.model.mirror[seed] as usize;
            let offset = (center - self.posed[seed]) * Vec3::new(-1.0, 1.0, 1.0);
            out.push(self.footprint(twin, self.posed[twin] + offset, brush));
        }
        out
    }
}

/// Keep a displacement inside the anatomical limit with a soft knee.
pub fn limit(d: Vec3, max: f32) -> Vec3 {
    let len = d.length();
    let knee = 0.7 * max;
    if len <= knee || len == 0.0 {
        return d;
    }
    let span = max - knee;
    d * ((knee + span * ((len - knee) / span).tanh()) / len)
}

/// Accumulated weight per vertex so mirrored footprints that overlap at the
/// midline do not double the edit.
fn overlap(prints: &[Footprint]) -> std::collections::HashMap<usize, f32> {
    let mut total = std::collections::HashMap::new();
    for f in prints {
        for (v, w) in &f.vertices {
            *total.entry(*v).or_insert(0.0) += *w;
        }
    }
    total
}

/// Drag the footprint by `displacement`, starting from `start`.
pub fn grab(model: &Model, prints: &[Footprint], start: &[Vec3], displacement: Vec3, delta: &mut [Vec3]) {
    let total = overlap(prints);
    let mut moved = std::collections::HashMap::new();
    for (k, f) in prints.iter().enumerate() {
        let d = if k == 0 { displacement } else { displacement * Vec3::new(-1.0, 1.0, 1.0) };
        for (v, w) in &f.vertices {
            *moved.entry(*v).or_insert(Vec3::ZERO) += d * (*w / total[v].max(1.0));
        }
    }
    for (v, d) in moved {
        delta[v] = limit(start[v] + d, model.sculpt_limit[v]);
    }
}

/// One application of a non-grab brush.
pub fn dab(surface: &Surface, prints: &[Footprint], brush: &Brush, delta: &mut [Vec3]) {
    let total = overlap(prints);
    let model = surface.model;
    let radius = brush.radius * 1e-3;
    let mut next = Vec::new();
    for f in prints {
        for (v, w) in &f.vertices {
            let (v, w) = (*v, *w / total[v].max(1.0));
            let amount = w * brush.strength;
            let change = match brush.tool {
                Tool::Grab => continue,
                Tool::Pinch => {
                    let to = f.center - surface.posed[v];
                    (to - f.normal * to.dot(f.normal)) * amount * 0.16
                }
                Tool::Inflate => surface.normals[v] * (radius * 0.07 * amount),
                Tool::Smooth => {
                    let ring = model.neighbors(v);
                    let n = ring.len().max(1) as f32;
                    let mean = |q: &[Vec3]| ring.iter().map(|i| q[*i as usize]).sum::<Vec3>() / n;
                    let field = mean(delta) - delta[v];
                    let shape = mean(surface.rest) - surface.rest[v];
                    (field * 0.75 + shape * 0.25) * amount
                }
                Tool::Restore => -delta[v] * (amount * 0.35),
            };
            next.push((v, change));
        }
    }
    for (v, change) in next {
        delta[v] = limit(delta[v] + change, model.sculpt_limit[v]);
        if delta[v].length_squared() < 1e-14 {
            delta[v] = Vec3::ZERO;
        }
    }
}

/// Where a scripted stroke lands.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Target {
    /// A rig handle id, for example `cheek_l`.
    Handle { handle: String },
    /// A point in millimeters; the nearest skin vertex is used.
    Point { point: [f32; 3] },
}

/// A complete brush stroke that does not depend on a camera.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Stroke {
    #[serde(flatten)]
    pub brush: Brush,
    pub at: Target,
    /// Grab only: displacement in millimeters. +x is the character's left, +y
    /// up and +z forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub displacement: Option<[f32; 3]>,
    /// Other tools: how many times the brush is applied, 1 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
}

impl Target {
    pub fn vertex(&self, model: &Model, posed: &[Vec3]) -> Result<usize> {
        match self {
            Self::Handle { handle } => Ok(model.handles[model.handle(handle)?].vertex),
            Self::Point { point } => {
                let p = Vec3::from(*point) * 1e-3;
                if !p.is_finite() {
                    return Err(Error::Invalid("point must be finite".into()));
                }
                let near = (0..model.vertex_count())
                    .filter(|v| model.sculpt_limit[*v] > 0.0)
                    .min_by(|a, b| posed[*a].distance_squared(p).total_cmp(&posed[*b].distance_squared(p)))
                    .ok_or_else(|| Error::Invalid("the model has no editable surface".into()))?;
                if posed[near].distance(p) > 0.03 {
                    return Err(Error::Invalid("point is more than 30 mm away from the skin".into()));
                }
                Ok(near)
            }
        }
    }
}
