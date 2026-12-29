//! Inverse blendshape solve for direct manipulation.
//!
//! Dragging a handle asks which expression weights put it there. Following
//! Lewis and Anjyo's direct manipulation blendshapes, the solve is a least
//! squares fit that also minimizes how far the weights move from where the
//! drag began, with every weight kept inside 0..1.

use glam::Vec3;

use crate::expression::is_gaze_shape;
use crate::model::Model;

pub struct Goal {
    pub handle: usize,
    /// Desired displacement from the start of the drag, in meters.
    pub displacement: Vec3,
}

const PIN: f32 = 0.045;
const RIDGE: f32 = 0.35;
const SWEEPS: usize = 80;

/// Weights that bring the goals closest to their targets, starting at `start`.
pub fn solve(model: &Model, goals: &[Goal], start: &[f32]) -> Vec<f32> {
    let mm = 1000.0;
    // Only shapes that visibly move a goal take part.
    let active: Vec<usize> = (0..model.expression_names.len())
        .filter(|k| {
            let name = &model.expression_names[*k];
            !is_gaze_shape(name)
                && !name.starts_with("tongue")
                && goals.iter().any(|g| model.expressions.at(*k, model.handles[g.handle].vertex).length() * mm > 0.4)
        })
        .collect();
    let mut rows: Vec<(f32, Vec3, Vec<Vec3>)> = Vec::new();
    for (h, handle) in model.handles.iter().enumerate() {
        let goal = goals.iter().find(|g| g.handle == h);
        let weight = if goal.is_some() { 1.0 } else { PIN };
        let target = goal.map_or(Vec3::ZERO, |g| g.displacement * mm);
        rows.push((weight, target, active.iter().map(|k| model.expressions.at(*k, handle.vertex) * mm).collect()));
    }
    let mut step = vec![0.0f32; active.len()];
    let mut residual: Vec<Vec3> = rows.iter().map(|r| r.1).collect();
    let curvature: Vec<f32> =
        (0..active.len()).map(|j| rows.iter().map(|(w, _, b)| w * b[j].length_squared()).sum::<f32>()).collect();
    let scale = curvature.iter().copied().fold(1.0, f32::max);
    for _ in 0..SWEEPS {
        let mut change = 0.0f32;
        for j in 0..active.len() {
            // Large shapes pay proportionally, so a small drag does not open
            // the jaw to nudge a lip.
            let ridge = RIDGE + 0.02 * curvature[j] + 0.004 * scale;
            let pull: f32 = rows.iter().zip(&residual).map(|((w, _, b), r)| w * b[j].dot(*r)).sum();
            let wanted = step[j] + (pull - ridge * step[j]) / (curvature[j] + ridge);
            let base = start[active[j]];
            let next = wanted.clamp(-base, 1.0 - base);
            let d = next - step[j];
            if d != 0.0 {
                step[j] = next;
                for ((_, _, b), r) in rows.iter().zip(&mut residual) {
                    *r -= b[j] * d;
                }
                change = change.max(d.abs());
            }
        }
        if change < 1e-5 {
            break;
        }
    }
    let mut out = start.to_vec();
    for (j, k) in active.iter().enumerate() {
        let w = out[*k] + step[j];
        out[*k] = if w < 0.002 { 0.0 } else { w.min(1.0) };
    }
    out
}
