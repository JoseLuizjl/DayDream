//! Builds render strands from guides: interpolation, volume, locks, curl,
//! weaves and irregularity, in that order.
//!
//! Strands are built once, next to the guides at rest. Moving the guides
//! moves the finished strands, so none of this repeats per frame.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};
use rayon::prelude::*;

use super::area::{Root, sown};
use super::carry::{first_frame, frames};
use super::field::Field;
use super::light::{Volume, pack, shade};
use super::near::Near;
use super::noise::{drift, hash, signed, unit};
use super::{Area, Attach, Group, Guides, Paint, Weave};
use crate::model::{Model, smoothstep};

/// Most points a group may produce.
const BUDGET: usize = 700_000;
const MIN_POINTS: usize = 4;
const MAX_POINTS: usize = 72;
/// Woven bundles cross many times along a strand.
const MAX_WOVEN_POINTS: usize = 160;

pub struct Strands {
    /// Points per strand.
    pub per: usize,
    /// In the space of the template head.
    pub points: Vec<Vec3>,
    /// Diameter at the root in meters.
    pub width: Vec<f32>,
    /// The guides that carry a strand and the share of the first.
    pub guide: Vec<[u16; 2]>,
    pub blend: Vec<f32>,
    /// How far along its guides a strand ends, 0..1.
    pub reach: Vec<f32>,
    pub root: Vec<[u16; 3]>,
    pub bary: Vec<[f32; 3]>,
    /// Pigment offset, gray threshold, highlight shift and flyaway flag.
    pub tint: Vec<[u8; 4]>,
    /// Hair between each point and the light; see [`super::light`].
    pub light: Vec<[u8; 4]>,
    /// Light that gets through to each vertex of the head; empty for sparse
    /// hair and drafts.
    pub shade: Vec<[u8; 4]>,
    /// The guides after the length setting; `guide` refers to these.
    pub guides: Guides,
}

impl Strands {
    pub fn count(&self) -> usize {
        self.width.len()
    }
    pub fn strand(&self, k: usize) -> &[Vec3] {
        &self.points[k * self.per..(k + 1) * self.per]
    }
}

/// Position at `u` in 0..1 along a polyline, rounded through its points.
fn along(line: &[Vec3], u: f32) -> Vec3 {
    let x = u.clamp(0.0, 1.0) * (line.len() - 1) as f32;
    let i = (x as usize).min(line.len() - 2);
    let f = x - i as f32;
    let (b, c) = (line[i], line[i + 1]);
    let a = if i == 0 { b * 2.0 - c } else { line[i - 1] };
    let d = if i + 2 == line.len() { c * 2.0 - b } else { line[i + 2] };
    b + 0.5 * f * ((c - a) + f * ((2.0 * a - 5.0 * b + 4.0 * c - d) + f * (3.0 * (b - c) + d - a)))
}

pub fn length(line: &[Vec3]) -> f32 {
    line.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Evenly spaced points over the first `keep` meters, continuing straight
/// past the end when the line is shorter.
pub fn resample(line: &[Vec3], keep: f32, per: usize) -> Vec<Vec3> {
    let last = line.len() - 1;
    let end = (line[last] - line[last - 1]).normalize_or(Vec3::NEG_Y);
    let (mut i, mut passed) = (0, 0.0);
    (0..per)
        .map(|k| {
            let at = keep * k as f32 / (per - 1) as f32;
            while i < last && passed + line[i].distance(line[i + 1]) < at {
                passed += line[i].distance(line[i + 1]);
                i += 1;
            }
            if i == last {
                return line[last] + end * (at - passed);
            }
            let long = line[i].distance(line[i + 1]).max(1e-9);
            line[i].lerp(line[i + 1], (at - passed) / long)
        })
        .collect()
}

/// The guides with the group's length applied.
pub fn shaped(group: &Group) -> Guides {
    let scale = group.shape.length;
    let mut g = group.guides.as_ref().clone();
    if scale != 1.0 {
        let per = g.per;
        g.points.par_chunks_exact_mut(per).for_each(|line| {
            let next = resample(line, length(line) * scale, per);
            line.copy_from_slice(&next);
        });
    }
    g
}

/// Away from the middle of the head and neck.
fn outward(p: Vec3) -> Vec3 {
    (p - Vec3::new(0.0, p.y.clamp(0.15, 0.315), 0.0)).normalize_or(Vec3::Y)
}

/// Where a guide heads from its root, shortly after it and halfway. Long hair
/// from both sides of a part ends up hanging the same way.
type Lean = [Vec3; 2];

fn lean(line: &[Vec3]) -> Lean {
    [(line.len() / 5).max(1), line.len() / 2].map(|i| (line[i] - line[0]).normalize_or(Vec3::Y))
}

fn alike(a: &Lean, b: &Lean) -> bool {
    a[0].dot(b[0]) > 0.55 && a[1].dot(b[1]) > 0.55
}

/// The two closest guides that take a similar way, so that strands never
/// bridge a part.
fn carriers(root: Vec3, starts: &Near, lean: &[Lean]) -> ([u16; 2], f32) {
    let (first, a) = starts.closest(root, 1.0, |_| true).unwrap_or_default();
    let a = a.sqrt() + 1e-4;
    let second = starts.closest(root, 4.0 * a + 0.03, |k| k != first && alike(&lean[k], &lean[first]));
    let (second, share) = second.map_or((first, 1.0), |(k, b)| (k, (b.sqrt() + 1e-4) / (a + b.sqrt() + 1e-4)));
    ([first as u16, second as u16], share)
}

struct Seedling {
    root: Root,
    guide: [u16; 2],
    blend: f32,
}

struct Builder<'a> {
    group: &'a Group,
    guides: &'a Guides,
    turn: Vec<Vec<Quat>>,
    long: Vec<f32>,
    per: usize,
}

impl Builder<'_> {
    fn reach(&self, k: usize) -> f32 {
        let s = &self.group.shape;
        1.0 - 0.65 * s.length_variation * unit(self.group.seed, k as u32, 1).powf(1.5)
    }

    /// The strand before any detail: a blend of its guides, moved to its root.
    fn base(&self, k: usize, s: &Seedling, u: f32) -> Vec3 {
        let step = |g: u16| {
            let line = self.guides.guide(g as usize);
            along(line, u) - line[0]
        };
        let path = step(s.guide[0]) * s.blend + if s.blend < 1.0 { step(s.guide[1]) * (1.0 - s.blend) } else { Vec3::ZERO };
        let p = s.root.position + path;
        let depth = unit(self.group.seed, k as u32, 2).powf(0.7);
        let volume = self.group.shape.volume * 1e-3 * (1.0 - 0.75 * self.group.material.wetness);
        p + outward(p) * (volume * depth * smoothstep(0.0, 0.3, u))
    }

    /// Sideways and outward axes across the strand at `u`.
    fn across(&self, s: &Seedling, u: f32, p: Vec3) -> (Vec3, Vec3) {
        let turns = &self.turn[s.guide[0] as usize];
        let t = turns[((u * turns.len() as f32) as usize).min(turns.len() - 1)] * Vec3::Z;
        let side = t.cross(outward(p));
        // Hair pointing straight out has no sideways; use the guide frame.
        let own = turns[0] * Vec3::X;
        let side = (side + (own - t * own.dot(t)) * 0.15).normalize_or(own);
        (side, side.cross(t))
    }

    fn paint(&self, s: &Seedling, p: Paint) -> f32 {
        let at = |g: u16| self.guides.paint(g as usize, p);
        at(s.guide[0]) * s.blend + at(s.guide[1]) * (1.0 - s.blend)
    }

    /// Curl phase after `arc` meters, with turns skipped or reversed.
    fn phase(&self, owner: u32, arc: f32, pitch: f32) -> f32 {
        let breaks = self.group.shape.curl_breaks;
        if breaks == 0.0 {
            return arc / pitch * TAU;
        }
        let (whole, part) = ((arc / pitch) as u32, (arc / pitch).fract());
        let pace = |turn: u32| match unit(self.group.seed ^ 0x51, owner, turn) {
            r if r < breaks * 0.30 => -1.0,
            r if r < breaks * 0.65 => 0.35,
            _ => 1.0,
        };
        ((0..whole).map(pace).sum::<f32>() + pace(whole) * part) * TAU
    }

    /// Position inside a twist, braid or lock around the guide.
    fn woven(&self, k: usize, s: &Seedling, u: f32, arc: f32, center: Vec3) -> Vec3 {
        let shape = &self.group.shape;
        let (side, out) = self.across(s, u, center);
        let radius = 0.5e-3 * shape.weave_diameter * (1.0 - 0.35 * u * shape.taper);
        let seed = self.group.seed ^ 0x77;
        let (spin, spread) = (unit(seed, k as u32, 0) * TAU, unit(seed, k as u32, 1).sqrt());
        let turn = arc / (shape.weave_pitch * 1e-3) * TAU;
        let bundle = (k % 3) as f32 / 3.0 * TAU;
        let (x, y, size) = match self.group.weave {
            Weave::Braid => (0.62 * (turn + bundle).sin(), 0.36 * (2.0 * (turn + bundle)).sin(), 0.44),
            Weave::Twist => {
                let a = turn + (k % 2) as f32 * 0.5 * TAU;
                (0.5 * a.cos(), 0.5 * a.sin(), 0.52)
            }
            Weave::Loc | Weave::None => (0.0, 0.0, 0.92),
        };
        // Fibers wind slowly inside their bundle.
        let a = spin + turn * 0.35;
        let matted = if self.group.weave == Weave::Loc { 1.0 + 0.16 * signed(seed, s.guide[0].into(), (arc * 250.0) as u32) } else { 1.0 };
        let (x, y) = ((x + size * spread * a.cos()) * matted, (y + size * spread * a.sin()) * matted);
        center + (side * x + out * y) * radius
    }
}

pub fn build(model: &Model, group: &Group) -> Strands {
    part_of(model, group, 1.0)
}

/// Fewer but wider strands, for hair that is changing under the pointer.
pub fn draft(model: &Model, group: &Group) -> Strands {
    part_of(model, group, 0.25)
}

fn part_of(model: &Model, group: &Group, share: f32) -> Strands {
    let guides = shaped(group);
    if group.direct { direct(model, group, guides) } else { grown(model, group, guides, share) }
}

/// Points needed to draw the bends of this group.
fn points_per_strand(group: &Group, long: f32) -> usize {
    let s = &group.shape;
    let curls = if s.curl > 0.02 { long / (s.curl_pitch * 1e-3) * 8.0 } else { 0.0 };
    let woven = matches!(group.weave, Weave::Braid | Weave::Twist);
    let (weave, most) = if woven { (long / (s.weave_pitch * 1e-3) * 9.0, MAX_WOVEN_POINTS) } else { (0.0, MAX_POINTS) };
    ((long / 0.008).max(curls).max(weave) as usize + 3).clamp(MIN_POINTS, most)
}

fn grown(model: &Model, group: &Group, guides: Guides, share: f32) -> Strands {
    let (shape, seed) = (&group.shape, group.seed);
    let field = model.skin_field();
    let n = guides.count();
    let starts: Vec<Vec3> = (0..n).map(|k| guides.guide(k)[0]).collect();
    let lean: Vec<Lean> = (0..n).map(|k| lean(guides.guide(k))).collect();
    let long: Vec<f32> = (0..n).map(|k| length(guides.guide(k))).collect();
    let mut sorted = long.clone();
    sorted.sort_by(f32::total_cmp);
    let per = points_per_strand(group, sorted[(n - 1) * 9 / 10]);

    let (drawn, hairs) = group.area.strands();
    let wanted = ((drawn as f32 * shape.density) as usize).min(BUDGET / per);
    let drawn = (wanted as f32 * share).ceil() as usize;
    let around = Near::new(&starts, 0.012);
    let sow = |seed: u32| {
        if group.attach == Attach::Tie {
            return (tied(&guides, &starts, drawn, shape.volume * 1e-3, seed), 0.0);
        }
        // A part of all roots, so that every strand stays where it was.
        let sown = sown(model, group.area, wanted, seed);
        let place = |root: &Root| {
            let root = *root;
            let (guide, blend) = carriers(root.position, &around, &lean);
            Seedling { root, guide, blend }
        };
        (sown.roots[..drawn.min(sown.roots.len())].par_iter().map(place).collect::<Vec<_>>(), sown.surface)
    };
    let (mut seeds, surface) = sow(seed);
    let sown = seeds.len();
    // Hair brushed thicker grows between the hairs that are there already.
    if (0..n).any(|k| guides.paint(k, Paint::Density) > 1.0) {
        seeds.extend(sow(seed ^ 0x3d).0);
    }
    let turn = (0..n).map(|k| frames(guides.guide(k), first_frame(guides.guide(k)[1] - starts[k]))).collect();
    let b = Builder { group, guides: &guides, turn, long, per };

    // Any prefix of the roots is evenly spread, so the first ones lead locks.
    let size = shape.clump_size * 1e-3;
    let leads = if group.weave != Weave::None || shape.clump == 0.0 && group.material.wetness == 0.0 {
        0
    } else if group.attach == Attach::Tie {
        n * 3
    } else {
        (surface / (size * size * 0.87)) as usize
    }
    .min(sown / 3);
    let lead_roots: Vec<Vec3> = seeds[..leads].iter().map(|s| s.root.position).collect();
    let lead_near = Near::new(&lead_roots, size);
    let lead_lines: Vec<Vec3> = (0..leads)
        .into_par_iter()
        .flat_map_iter(|k| {
            (0..per).map({
                let (b, s) = (&b, &seeds[k]);
                move |i| b.base(k, s, i as f32 / (per - 1) as f32)
            })
        })
        .collect();

    let kept = |k: &usize| unit(seed ^ 0x33, *k as u32, 0) < b.paint(&seeds[*k], Paint::Density) - (*k / sown) as f32;
    let keep: Vec<usize> = (0..sown).flat_map(|k| [k, k + sown]).filter(|k| *k < seeds.len()).filter(kept).collect();
    let lines: Vec<(Vec<Vec3>, f32, bool)> = keep
        .par_iter()
        .map(|k| {
            let s = &seeds[*k];
            let same = |j: usize| alike(&lean[seeds[j].guide[0] as usize], &lean[s.guide[0] as usize]);
            let lead = lead_near.closest(s.root.position, 3.0 * size, same);
            strand(&b, *k, s, lead.map(|(j, _)| (j as u32, &lead_lines[j * per..(j + 1) * per])), field)
        })
        .collect();

    // Fewer drawn strands than hairs: widen them to keep some of the coverage.
    let widen = (hairs * shape.density / wanted.max(1) as f32).max(1.0).powf(0.62) / share;
    let mut out = Strands {
        per,
        points: Vec::with_capacity(lines.len() * per),
        width: Vec::new(),
        guide: Vec::new(),
        blend: Vec::new(),
        reach: Vec::new(),
        root: Vec::new(),
        bary: Vec::new(),
        tint: Vec::new(),
        light: Vec::new(),
        shade: Vec::new(),
        guides: Guides::default(),
    };
    for (k, (line, reach, stray)) in keep.iter().zip(lines) {
        let s = &seeds[*k];
        out.points.extend(line);
        let vary = 1.0 + 0.22 * signed(seed, *k as u32, 5);
        out.width.push(shape.thickness * 1e-3 * widen * vary * if stray { 0.6 } else { 1.0 });
        out.guide.push(s.guide);
        out.blend.push(s.blend);
        out.reach.push(reach);
        out.root.push(s.root.triangle);
        out.bary.push(s.root.bary);
        out.tint.push(tint(seed, *k as u32, stray));
    }
    let dense = matches!(group.area, Area::Scalp | Area::Beard | Area::Pelt | Area::Mustache);
    if dense && !out.points.is_empty() {
        let volume = Volume::new(&out.points, per, |k| out.width[k], field);
        out.light = out.points.par_iter().map(|p| pack(volume.at(*p))).collect();
        if share == 1.0 {
            out.shade = shade(&volume, model);
        }
    } else {
        out.light = alone(&out.points, field);
    }
    out.guides = guides;
    out
}

/// Light around hairs too sparse to shade each other: only the head is in the
/// way.
fn alone(points: &[Vec3], field: &Field) -> Vec<[u8; 4]> {
    points
        .par_iter()
        .map(|p| {
            let lean = field.sample(*p).1 * -2.4;
            pack([0.6, lean.x, lean.y, lean.z])
        })
        .collect()
}

fn tint(seed: u32, k: u32, stray: bool) -> [u8; 4] {
    let byte = |b: u32| (hash(seed ^ 0x19, k, b) >> 24) as u8;
    [byte(0), byte(1), byte(2), if stray { 255 } else { 0 }]
}

/// Strands spread over the cross section of a tail.
fn tied(guides: &Guides, starts: &[Vec3], count: usize, radius: f32, seed: u32) -> Vec<Seedling> {
    (0..count)
        .map(|k| {
            let g = k % starts.len();
            let frame = first_frame(guides.guide(g)[1] - starts[g]);
            let (a, r) = (unit(seed, k as u32, 8) * TAU, unit(seed, k as u32, 9).sqrt() * radius);
            let position = starts[g] + frame * Vec3::new(a.cos() * r, a.sin() * r, 0.0);
            let root = Root { triangle: guides.root[g], bary: guides.bary[g], position, normal: frame.z_axis };
            Seedling { root, guide: [g as u16; 2], blend: 1.0 }
        })
        .collect()
}

fn strand(b: &Builder, k: usize, s: &Seedling, lead: Option<(u32, &[Vec3])>, field: &Field) -> (Vec<Vec3>, f32, bool) {
    let (g, shape, wet) = (b.group, &b.group.shape, b.group.material.wetness);
    let (id, seed) = (k as u32, g.seed);
    let long = b.long[s.guide[0] as usize] * s.blend + b.long[s.guide[1] as usize] * (1.0 - s.blend);
    let reach = b.reach(k);
    let stray = unit(seed, id, 3) < shape.flyaways * 0.22 * (1.0 - wet);
    let frizz = shape.frizz * b.paint(s, Paint::Frizz) * (1.0 - 0.8 * wet);
    let curl = (shape.curl * b.paint(s, Paint::Curl)).min(1.5) * (1.0 - 0.35 * wet);
    let gather = (shape.clump * b.paint(s, Paint::Clump)).max(0.92 * wet).min(0.97);
    let gather = if stray { 0.15 * gather } else { gather * (0.72 + 0.28 * unit(seed, id, 4)) };
    let owner = lead.map_or(s.guide[0] as u32 | 0x8000, |l| l.0);
    let loose = 1.0 - shape.curl_lock;
    let pitch = shape.curl_pitch * 1e-3 * (1.0 + 0.3 * loose * signed(seed, id, 6));
    let offset = unit(seed ^ 0x51, owner, 999) * TAU + 0.5 * TAU * loose * signed(seed, id, 7);
    let radius = 0.5e-3 * shape.curl_diameter * curl * (1.0 + 0.25 * signed(seed ^ 0x51, owner, 998) + 0.2 * loose * signed(seed, id, 8));
    let wild = if stray { 3.0 } else { 1.0 };
    let line = (0..b.per)
        .map(|i| {
            let v = i as f32 / (b.per - 1) as f32;
            let u = v * reach;
            let arc = u * long;
            let mut p = b.base(k, s, u);
            let mut joined = 1.0;
            if g.weave != Weave::None {
                let guide = along(b.guides.guide(s.guide[0] as usize), u);
                // Hair runs from its root into the weave.
                p = p.lerp(b.woven(k, s, u, arc, guide), smoothstep(0.0, 0.012, arc));
            } else if let Some((_, lines)) = lead {
                let x = u * (b.per - 1) as f32;
                let i = (x as usize).min(b.per - 2);
                let center = lines[i].lerp(lines[i + 1], x - i as f32);
                // Curls form close to the skin; straight hair joins towards the tips.
                joined = smoothstep(0.0, 1.0, u.powf(0.62 - 0.30 * curl.min(1.0)));
                p = p.lerp(center, gather * joined);
            }
            if curl > 0.0 {
                let a = b.phase(owner, arc, pitch) + offset;
                let ramp = smoothstep(shape.curl_start * 0.6, shape.curl_start + 0.12, u);
                let (side, out) = b.across(s, u, p);
                p += (side * a.cos() + out * (a.sin() * (1.0 - shape.curl_flatness))) * (radius * ramp * (0.25 + 0.75 * joined));
            }
            let rough = (0.35 + 1.9 * u) * 1e-3 * frizz * wild * (long / 0.06).clamp(0.25, 1.6);
            p += drift(seed ^ 0x2b, id, arc / 0.014) * rough;
            if stray {
                p += (outward(p) + drift(seed ^ 0x2c, id, 1.5 * u)) * (0.05 * long.min(0.16) * u);
            }
            if i == 0 { s.root.position } else { field.clear(p, 4e-4 * smoothstep(0.0, 0.004, arc)) }
        })
        .collect();
    (line, reach, stray)
}

/// Every guide is one hair. A density above 1 adds hairs between neighbors.
fn direct(model: &Model, group: &Group, guides: Guides) -> Strands {
    let (n, per) = (guides.count(), guides.per);
    let starts: Vec<Vec3> = (0..n).map(|k| guides.guide(k)[0]).collect();
    let lean: Vec<Lean> = (0..n).map(|k| lean(guides.guide(k))).collect();
    let (mut kept, mut points) = (Vec::new(), Vec::new());
    for k in 0..n {
        let dense = group.shape.density * guides.paint(k, Paint::Density);
        let chance = |of: u32| unit(group.seed ^ 0x33, k as u32, of);
        if chance(0) < dense {
            kept.push(k);
            points.extend_from_slice(guides.guide(k));
        }
        if chance(1) < dense - 1.0 {
            let near = |j: &usize| starts[*j].distance_squared(starts[k]);
            let beside = (0..n).filter(|j| *j != k && alike(&lean[*j], &lean[k])).min_by(|a, b| near(a).total_cmp(&near(b)));
            if let Some(j) = beside.filter(|j| near(j) < 0.004 * 0.004) {
                kept.push(k);
                let share = 0.2 + 0.25 * chance(2);
                points.extend((0..per).map(|i| guides.guide(k)[i].lerp(guides.guide(j)[i], share)));
            }
        }
    }
    Strands {
        per: guides.per,
        light: alone(&points, model.skin_field()),
        shade: Vec::new(),
        points,
        width: kept.iter().map(|k| group.shape.thickness * 1e-3 * (1.0 + 0.2 * signed(group.seed, *k as u32, 5))).collect(),
        guide: kept.iter().map(|k| [*k as u16; 2]).collect(),
        blend: vec![1.0; kept.len()],
        reach: vec![1.0; kept.len()],
        root: kept.iter().map(|k| guides.root[*k]).collect(),
        bary: kept.iter().map(|k| guides.bary[*k]).collect(),
        tint: kept.iter().map(|k| tint(group.seed, *k as u32, false)).collect(),
        guides,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_length_and_extends_straight() {
        let line = [Vec3::ZERO, Vec3::new(0.0, -0.03, 0.0), Vec3::new(0.0, -0.04, 0.0)];
        let cut = resample(&line, 0.02, 5);
        assert!((length(&cut) - 0.02).abs() < 1e-6);
        let grown = resample(&line, 0.08, 9);
        assert!((length(&grown) - 0.08).abs() < 1e-6);
        assert!((grown[8] - Vec3::new(0.0, -0.08, 0.0)).length() < 1e-6);
    }
}
