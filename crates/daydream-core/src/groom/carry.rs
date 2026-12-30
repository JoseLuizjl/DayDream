//! Moves guides, which live on the template head, onto the current one.

use glam::{Mat3, Quat, Vec3};
use rayon::prelude::*;

use super::strands::Strands;
use super::{Attach, Guides};
use crate::export::root_frame;
use crate::model::{Model, smoothstep};

/// Guides on the current head. Short hair turns with the skin under its root.
/// Otherwise the root follows its triangle exactly and the length follows a
/// smooth blend of nearby surface motion.
pub fn carry(model: &Model, guides: &Guides, attach: Attach, posed: &[Vec3]) -> Vec<Vec3> {
    if attach == Attach::Skin {
        let line = |k: usize| {
            let (turn, from) = (root_turn(model, guides, posed, k), guides.guide(k)[0]);
            let to = from + root_shift(model, guides, posed, k);
            guides.guide(k).iter().map(move |p| to + turn * (*p - from))
        };
        return (0..guides.count()).flat_map(line).collect();
    }
    let anchors: Vec<(Vec3, Vec3)> =
        model.anchors.iter().map(|v| (model.positions[*v as usize], posed[*v as usize] - model.positions[*v as usize])).collect();
    let mut out = guides.points.clone();
    if anchors.iter().all(|a| a.1 == Vec3::ZERO) {
        return out;
    }
    out.par_chunks_exact_mut(guides.per).enumerate().for_each(|(k, line)| {
        let root = root_shift(model, guides, posed, k);
        for (i, p) in line.iter_mut().enumerate() {
            let s = i as f32 / (guides.per - 1) as f32;
            *p += root.lerp(surface_shift(&anchors, *p), smoothstep(0.0, 0.35, s));
        }
    });
    out
}

/// Apply a change made on the current head to the guides.
pub fn uncarry(model: &Model, guides: &mut Guides, attach: Attach, posed: &[Vec3], before: &[Vec3], after: &[Vec3]) {
    for k in 0..guides.count() {
        let back = if attach == Attach::Skin { root_turn(model, guides, posed, k).conjugate() } else { Quat::IDENTITY };
        for i in k * guides.per + 1..(k + 1) * guides.per {
            guides.points[i] += back * (after[i] - before[i]);
        }
    }
}

fn root_shift(model: &Model, g: &Guides, posed: &[Vec3], k: usize) -> Vec3 {
    let ids = g.root[k].map(usize::from);
    (0..3).map(|i| (posed[ids[i]] - model.positions[ids[i]]) * g.bary[k][i]).sum()
}

/// Weighted motion of the four closest anchors.
fn surface_shift(anchors: &[(Vec3, Vec3)], p: Vec3) -> Vec3 {
    let mut best = [(f32::MAX, Vec3::ZERO); 4];
    for (at, shift) in anchors {
        let d = at.distance_squared(p);
        if d < best[3].0 {
            let slot = best.iter().position(|b| d < b.0).unwrap_or(3);
            best[slot..].rotate_right(1);
            best[slot] = (d, *shift);
        }
    }
    let weight = |d: f32| 1.0 / (d.sqrt() + 0.004).powi(2);
    best.iter().map(|(d, s)| *s * weight(*d)).sum::<Vec3>() / best.iter().map(|(d, _)| weight(*d)).sum::<f32>()
}

/// Rotation of the skin under a root since the template.
pub fn root_turn(model: &Model, g: &Guides, posed: &[Vec3], k: usize) -> Quat {
    let at = |p: &[Vec3]| root_frame(g.root[k].map(|v| p[v as usize]));
    Quat::from_mat3(&(at(posed) * at(&model.positions).transpose())).normalize()
}

/// Any frame whose z axis is `along`.
pub fn first_frame(along: Vec3) -> Mat3 {
    let z = along.normalize_or(Vec3::Y);
    let x = z.any_orthonormal_vector();
    Mat3::from_cols(x, z.cross(x), z)
}

/// One frame per segment, transported from the first without twisting.
pub fn frames(line: &[Vec3], first: Mat3) -> Vec<Quat> {
    let mut frame = Quat::from_mat3(&first);
    let mut z = first.z_axis;
    line.windows(2)
        .map(|w| {
            let next = (w[1] - w[0]).normalize_or(z);
            frame = (Quat::from_rotation_arc(z, next) * frame).normalize();
            z = next;
            frame
        })
        .collect()
}

/// Rotation of every guide point from the groomed to the current shape.
pub fn turns(model: &Model, guides: &Guides, current: &[Vec3], posed: &[Vec3], attach: Attach) -> Vec<Quat> {
    let per = guides.per;
    (0..guides.count())
        .into_par_iter()
        .flat_map_iter(|k| {
            let (was, now) = (guides.guide(k), &current[k * per..(k + 1) * per]);
            let first = first_frame(was[1] - was[0]);
            let turn = if attach == Attach::Tie { Quat::IDENTITY } else { root_turn(model, guides, posed, k) };
            let (a, b) = (frames(was, first), frames(now, Mat3::from_quat(turn) * first));
            (0..per).map(move |i| {
                let i = i.min(per - 2);
                (b[i] * a[i].conjugate()).normalize()
            })
        })
        .collect()
}

/// Strands on the current head, as the viewport draws them. `now` holds the
/// guides from [`carry`] or a simulation.
pub fn place(model: &Model, attach: Attach, s: &Strands, now: &[Vec3], posed: &[Vec3]) -> Vec<Vec3> {
    let (g, per) = (&s.guides, s.per);
    let turn = if attach == Attach::Skin { Vec::new() } else { turns(model, g, now, posed, attach) };
    let mut out = s.points.clone();
    out.par_chunks_exact_mut(per).enumerate().for_each(|(k, line)| {
        let ids = s.root[k].map(usize::from);
        let at = |p: &[Vec3]| (0..3).map(|i| p[ids[i]] * s.bary[k][i]).sum::<Vec3>();
        let shift = at(posed) - at(&model.positions);
        if attach == Attach::Skin {
            let frame = |p: &[Vec3]| root_frame(ids.map(|v| p[v]));
            let (turn, from) = (frame(posed) * frame(&model.positions).transpose(), line[0]);
            line.iter_mut().for_each(|p| *p = from + shift + turn * (*p - from));
            return;
        }
        let from = line[0];
        let mut root = Vec3::ZERO;
        for (i, p) in line.iter_mut().enumerate() {
            let u = i as f32 / (per - 1) as f32;
            let x = u * s.reach[k] * (g.per - 1) as f32;
            let j = (x as usize).min(g.per - 2);
            let f = x - j as f32;
            let q = *p;
            let by = |guide: u16| {
                let a = guide as usize * g.per + j;
                let rest = g.points[a].lerp(g.points[a + 1], f);
                now[a].lerp(now[a + 1], f) + turn[a].lerp(turn[a + 1], f) * (q - rest)
            };
            *p = by(s.guide[k][0]) * s.blend[k] + by(s.guide[k][1]) * (1.0 - s.blend[k]);
            if i == 0 && attach != Attach::Tie {
                root = from + shift - *p;
            }
            *p += root * (1.0 - smoothstep(0.0, 0.35, u));
        }
    });
    out
}
