//! Grooming brushes. They edit guides; strands follow.

use glam::Vec3;
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::field::Field;
use super::noise::unit;
use super::strands::{length, resample};
use super::{PAINTS, Paint};
use crate::error::{Result, check_range};
use crate::model::smoothstep;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroomTool {
    /// Drag hair in the direction of the stroke.
    Comb,
    /// Make hair longer; inverted, shorter.
    Grow,
    /// Cut hair where the brush touches it.
    Cut,
    /// Raise hair from the skin; inverted, flatten it.
    Lift,
    /// Even out direction and length between neighbors.
    Smooth,
    /// Push hair to both sides of the stroke.
    Part,
    /// Gather hair into locks; inverted, loosen it.
    Clump,
    /// Strengthen curls; inverted, straighten them.
    Curl,
    /// Roughen hair; inverted, tame it.
    Frizz,
    /// Thicken hair; inverted, thin it out.
    Density,
}

impl GroomTool {
    /// Name of a stroke in the history.
    pub fn label(self) -> String {
        match self {
            Self::Density => "Thicken hair".into(),
            tool => format!("{tool:?} hair"),
        }
    }
}

pub const RADIUS_MM: (f32, f32) = (3.0, 120.0);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroomBrush {
    pub tool: GroomTool,
    /// Radius in millimeters.
    pub radius: f32,
    /// 0..1.
    pub strength: f32,
    /// Do the opposite where the tool has one.
    #[serde(default)]
    pub invert: bool,
    /// Repeat on the other side of the head.
    #[serde(default)]
    pub symmetric: bool,
}

impl GroomBrush {
    pub fn validate(&self) -> Result<()> {
        check_range("radius", self.radius, RADIUS_MM.0, RADIUS_MM.1)?;
        check_range("strength", self.strength, 0.0, 1.0).map(drop)
    }
}

/// What a brush touches.
#[derive(Debug, Clone, Copy)]
pub enum Reach {
    /// Everything near a point.
    Ball(Vec3),
    /// Everything under the pointer, down to `depth` along the ray.
    Beam { origin: Vec3, direction: Vec3, depth: f32 },
}

impl Reach {
    /// Vector from the brush axis to a point.
    fn offset(self, p: Vec3) -> Option<Vec3> {
        match self {
            Self::Ball(c) => Some(p - c),
            Self::Beam { origin, direction, depth } => {
                let d = p - origin;
                let along = d.dot(direction);
                (along < depth).then(|| d - direction * along)
            }
        }
    }

    fn mirrored(self) -> Self {
        match self {
            Self::Ball(c) => Self::Ball(flip(c)),
            Self::Beam { origin, direction, depth } => Self::Beam { origin: flip(origin), direction: flip(direction), depth },
        }
    }
}

fn flip(p: Vec3) -> Vec3 {
    p * Vec3::new(-1.0, 1.0, 1.0)
}

/// One dab on guides of `per` points, given on the current head. `drag` is
/// the movement since the last dab in meters. Returns whether anything was
/// touched.
pub fn dab(
    per: usize,
    paint: &mut [[f32; PAINTS]],
    current: &mut [Vec3],
    brush: &GroomBrush,
    reach: Reach,
    drag: Vec3,
    field: &Field,
) -> bool {
    let mut hit = stroke(per, paint, current, brush, reach, drag, field);
    if brush.symmetric {
        hit |= stroke(per, paint, current, brush, reach.mirrored(), flip(drag), field);
    }
    hit
}

fn stroke(
    per: usize,
    paint: &mut [[f32; PAINTS]],
    current: &mut [Vec3],
    brush: &GroomBrush,
    reach: Reach,
    drag: Vec3,
    field: &Field,
) -> bool {
    let radius = brush.radius * 1e-3;
    let weight = |p: Vec3| reach.offset(p).map_or(0.0, |d| 1.0 - smoothstep(0.35, 1.0, d.length() / radius));
    let sign = if brush.invert { -1.0 } else { 1.0 };
    let force = brush.strength * sign;

    let slot = match brush.tool {
        GroomTool::Clump => Some(Paint::Clump),
        GroomTool::Curl => Some(Paint::Curl),
        GroomTool::Frizz => Some(Paint::Frizz),
        GroomTool::Density => Some(Paint::Density),
        _ => None,
    };
    if let Some(slot) = slot {
        let top: f32 = if slot == Paint::Density { 2.0 } else { 3.0 };
        let mut hit = false;
        for (line, paint) in current.chunks_exact(per).zip(paint) {
            let w = line.iter().map(|p| weight(*p)).fold(0.0, f32::max);
            hit |= w > 0.0;
            let v = &mut paint[slot as usize];
            *v = (*v + 0.12 * force * w).clamp(0.0, top.max(*v));
        }
        return hit;
    }

    let mean = (brush.tool == GroomTool::Smooth).then(|| neighborhood(current, per, &weight));
    let across = {
        let axis = match reach {
            Reach::Beam { direction, .. } => direction,
            Reach::Ball(c) => field.sample(c).1,
        };
        drag.cross(axis).normalize_or_zero()
    };
    let edited: Vec<bool> = current
        .par_chunks_exact_mut(per)
        .enumerate()
        .map(|(k, line)| {
            if !line.iter().any(|p| weight(*p) > 0.0) {
                return false;
            }
            let was: Vec<Vec3> = line.to_vec();
            let long = length(&was);
            let arc = |i: usize| i as f32 / (per - 1) as f32;
            match brush.tool {
                GroomTool::Comb => push(line, |i, p| drag * (weight(p) * brush.strength * smoothstep(0.0, 0.25, arc(i))), field),
                GroomTool::Part => push(
                    line,
                    |_, p| {
                        let side = reach.offset(p).unwrap_or(Vec3::ZERO).dot(across);
                        across * side.signum() * (weight(p) * brush.strength * drag.length().min(radius) * 0.8)
                    },
                    field,
                ),
                GroomTool::Lift => push(line, |i, p| field.sample(p).1 * (weight(p) * force * 0.0022 * (0.3 + arc(i))), field),
                GroomTool::Smooth => {
                    if let Some((edges, typical)) = &mean {
                        let w = 0.35 * brush.strength * line.iter().map(|p| weight(*p)).fold(0.0, f32::max);
                        let keep = long + (typical - long) * w * 0.5;
                        for i in 1..per {
                            let own = (was[i] - was[i - 1]).normalize_or(edges[i]);
                            line[i] = line[i - 1] + own.lerp(edges[i], w).normalize_or(own) * (keep / (per - 1) as f32);
                        }
                        settle(line, field);
                    }
                }
                GroomTool::Grow => {
                    // Uneven growth looks natural; equal steps look mown.
                    let vary = 0.8 + 0.4 * unit(3, k as u32, 0);
                    let w = line.iter().map(|p| weight(*p)).fold(0.0, f32::max);
                    let next = (long * (1.0 + 0.035 * force * w * vary)).clamp(0.0015, 0.9);
                    line.copy_from_slice(&resample(&was, next, per));
                    settle(line, field);
                }
                GroomTool::Cut => {
                    let first = (1..per).find(|i| reach.offset(line[*i]).is_some_and(|d| d.length() < radius));
                    if let Some(i) = first {
                        let next = (long * (i as f32 - 0.5) / (per - 1) as f32).max(0.0015);
                        line.copy_from_slice(&resample(&was, next, per));
                    }
                }
                _ => {}
            }
            line.iter_mut().for_each(|p| *p = if p.is_finite() { *p } else { was[0] });
            true
        })
        .collect();
    edited.contains(&true)
}

/// Displace points, then restore segment lengths from the root outwards.
fn push(line: &mut [Vec3], by: impl Fn(usize, Vec3) -> Vec3, field: &Field) {
    let long: Vec<f32> = line.windows(2).map(|w| w[0].distance(w[1])).collect();
    for (i, p) in line.iter_mut().enumerate().skip(1) {
        *p += by(i, *p);
    }
    for i in 1..line.len() {
        let e = (line[i] - line[i - 1]).normalize_or(Vec3::Y);
        let q = field.clear(line[i - 1] + e * long[i - 1], 6e-4);
        // Clearing the skin changes the length; settle for the direction.
        line[i] = line[i - 1] + (q - line[i - 1]).normalize_or(e) * long[i - 1];
    }
}

fn settle(line: &mut [Vec3], field: &Field) {
    push(line, |_, _| Vec3::ZERO, field);
}

/// Mean segment directions and length of the guides under the brush.
fn neighborhood(current: &[Vec3], per: usize, weight: &impl Fn(Vec3) -> f32) -> (Vec<Vec3>, f32) {
    let (mut edges, mut long, mut total) = (vec![Vec3::ZERO; per], 0.0, 1e-9);
    for line in current.chunks_exact(per) {
        let w = line.iter().map(|p| weight(*p)).fold(0.0, f32::max);
        if w > 0.0 {
            (1..per).for_each(|i| edges[i] += (line[i] - line[i - 1]).normalize_or_zero() * w);
            long += length(line) * w;
            total += w;
        }
    }
    (edges.into_iter().map(|e| e.normalize_or(Vec3::Y)).collect(), long / total)
}
