//! Hairstyle presets, grown over the template head.
//!
//! A style is a function that lets guides follow a direction field over the
//! skin, plus the settings that turn them into strands.

use std::f32::consts::TAU;
use std::sync::Arc;

use glam::Vec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::area::{Root, lerp_table, scatter};
use super::noise::{drift, gaussian, unit};
use super::strands::resample;
use super::{Area, Attach, Group, Guides, Material, PAINTS, Physics, Shape, Weave};
use crate::error::{Error, Result};
use crate::export::root_frame;
use crate::model::{Model, smoothstep};

pub struct Style {
    pub id: &'static str,
    pub label: &'static str,
    pub area: Area,
    make: fn(&Model) -> Vec<Group>,
}

#[rustfmt::skip]
pub const STYLES: &[Style] = &[
    Style { id: "buzz", label: "Buzz cut", area: Area::Scalp, make: buzz },
    Style { id: "crop", label: "Textured crop", area: Area::Scalp, make: crop },
    Style { id: "side_part", label: "Side part", area: Area::Scalp, make: side_part },
    Style { id: "slick_back", label: "Slicked back", area: Area::Scalp, make: slick_back },
    Style { id: "bob", label: "Bob", area: Area::Scalp, make: bob },
    Style { id: "straight", label: "Long straight", area: Area::Scalp, make: straight },
    Style { id: "long", label: "Long waves", area: Area::Scalp, make: waves },
    Style { id: "ringlets", label: "Long curls", area: Area::Scalp, make: ringlets },
    Style { id: "bun", label: "Low bun", area: Area::Scalp, make: bun },
    Style { id: "ponytail", label: "Ponytail", area: Area::Scalp, make: ponytail },
    Style { id: "plait", label: "Single braid", area: Area::Scalp, make: plait },
    Style { id: "curls", label: "Natural curls", area: Area::Scalp, make: curls },
    Style { id: "coils", label: "Rounded coils", area: Area::Scalp, make: coils },
    Style { id: "box_braids", label: "Box braids", area: Area::Scalp, make: box_braids },
    Style { id: "locs", label: "Locs", area: Area::Scalp, make: locs },
    Style { id: "brow_natural", label: "Natural brows", area: Area::Brows, make: |m| authored(m, "brow_natural") },
    Style { id: "brow_full", label: "Full brows", area: Area::Brows, make: |m| authored(m, "brow_full") },
    Style { id: "brow_fine", label: "Fine brows", area: Area::Brows, make: |m| authored(m, "brow_fine") },
    Style { id: "lashes", label: "Lashes", area: Area::Lashes, make: |m| authored(m, "lashes") },
    Style { id: "mustache", label: "Mustache", area: Area::Mustache, make: mustache },
    Style { id: "stubble", label: "Stubble", area: Area::Beard, make: stubble },
    Style { id: "short_beard", label: "Short beard", area: Area::Beard, make: short_beard },
    Style { id: "full_beard", label: "Full beard", area: Area::Beard, make: full_beard },
    Style { id: "sideburns", label: "Sideburns", area: Area::Sideburns, make: sideburns },
    Style { id: "peach_fuzz", label: "Peach fuzz", area: Area::Face, make: peach_fuzz },
    Style { id: "body_hair", label: "Body hair", area: Area::Body, make: body_hair },
    Style { id: "short_fur", label: "Short fur", area: Area::Pelt, make: |m| fur(m, 0.011) },
    Style { id: "long_fur", label: "Long fur", area: Area::Pelt, make: |m| fur(m, 0.034) },
];

pub fn find(id: &str) -> Result<&'static Style> {
    STYLES.iter().find(|s| s.id == id).ok_or_else(|| Error::unknown("hairstyle", id, STYLES.iter().map(|s| s.id)))
}

/// Groups of a style, ready to add to a character.
pub fn make(model: &Model, id: &str) -> Result<Vec<Group>> {
    let style = find(id)?;
    let mut groups = (style.make)(model);
    groups.iter_mut().for_each(|g| g.style = style.id.to_owned());
    Ok(groups)
}

/// Hair as presets and version 1 projects describe it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choice {
    pub hair_style: String,
    pub hair_melanin: f32,
    pub hair_redness: f32,
    pub hair_gray: f32,
    pub brow_style: String,
    pub brow_density: f32,
    pub lash_length: f32,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            hair_style: "none".into(),
            hair_melanin: 0.8,
            hair_redness: 0.25,
            hair_gray: 0.0,
            brow_style: "natural".into(),
            brow_density: 0.9,
            lash_length: 1.0,
        }
    }
}

impl Choice {
    pub const FIELDS: [&'static str; 7] =
        ["hair_style", "hair_melanin", "hair_redness", "hair_gray", "brow_style", "brow_density", "lash_length"];

    /// Move the hair fields out of a serialized appearance.
    pub fn take(look: &mut serde_json::Map<String, serde_json::Value>) -> serde_json::Result<Self> {
        let own = Self::FIELDS.iter().filter_map(|f| look.remove(*f).map(|v| ((*f).to_owned(), v)));
        serde_json::from_value(serde_json::Value::Object(own.collect()))
    }

    pub fn groups(&self, model: &Model) -> Result<Vec<Group>> {
        let color = Material {
            melanin: pigment(self.hair_melanin).clamp(0.0, 1.0),
            redness: self.hair_redness.clamp(0.0, 1.0),
            gray: self.hair_gray.clamp(0.0, 1.0),
            ..Default::default()
        };
        let mut out = Vec::new();
        if self.hair_style != "none" {
            out.extend(make(model, &self.hair_style)?);
        }
        if self.brow_style != "none" && self.brow_density > 0.0 {
            let mut brows = make(model, &format!("brow_{}", self.brow_style))?;
            brows.iter_mut().for_each(|g| g.shape.density = self.brow_density.clamp(0.0, 1.0));
            out.extend(brows);
        }
        out.iter_mut().for_each(|g| copy_color(&mut g.material, &color));
        if self.lash_length > 0.0 {
            let mut lashes = make(model, "lashes")?;
            lashes.iter_mut().for_each(|g| g.shape.length = self.lash_length.clamp(0.1, 2.0));
            out.extend(lashes);
        }
        Ok(out)
    }
}

/// Version 1 darkness on the melanin scale.
fn pigment(old: f32) -> f32 {
    1.0 - (-3.4 * old * old).exp()
}

/// Copy what makes up the color, leaving the surface alone.
pub fn copy_color(to: &mut Material, from: &Material) {
    *to = Material {
        roughness: to.roughness,
        azimuthal_roughness: to.azimuthal_roughness,
        cuticle_tilt: to.cuticle_tilt,
        wetness: to.wetness,
        ..*from
    };
}

#[rustfmt::skip]
const HAIRLINE: [(f32, f32); 14] = [
    (0.0, 0.3625), (20.0, 0.3640), (38.0, 0.3600), (52.0, 0.3470), (62.0, 0.3290), (70.0, 0.3080), (80.0, 0.2860),
    (92.0, 0.3000), (105.0, 0.3060), (118.0, 0.2920), (130.0, 0.2620), (145.0, 0.2380), (165.0, 0.2280), (180.0, 0.2300),
];

/// Height above the hairline.
fn rise(p: Vec3) -> f32 {
    p.y - lerp_table(p.x.abs().atan2(p.z - 0.015).to_degrees(), &HAIRLINE)
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a.lerp(b, t)
}

/// One growing guide.
struct Sprout {
    at: Vec3,
    normal: Vec3,
    /// Distance along the hair so far.
    s: f32,
    root: Vec3,
    /// 1 once the guide has left the head and hangs freely.
    loose: f32,
    /// Index for random values.
    id: u32,
}

struct Growth<F, L, H, S> {
    flow: F,
    length: L,
    /// Height above the skin at which a guide slides.
    layer: H,
    stop: S,
    /// Share of the skin normal in the first direction.
    start: f32,
    /// Resistance to turning per step.
    stiffness: f32,
    step: f32,
    /// Follow the curve of the head down instead of growing past it.
    hug: bool,
}

fn never(_: Vec3) -> bool {
    false
}

fn grow<F, L, H, S>(model: &Model, roots: &[Root], per: usize, g: Growth<F, L, H, S>) -> Guides
where
    F: Fn(&Sprout) -> Vec3 + Sync,
    L: Fn(&Sprout) -> f32 + Sync,
    H: Fn(&Sprout) -> f32 + Sync,
    S: Fn(Vec3) -> bool + Sync,
{
    let field = model.skin_field();
    let lines: Vec<Vec<Vec3>> = roots
        .par_iter()
        .enumerate()
        .map(|(k, r)| {
            let mut a = Sprout { at: r.position, normal: r.normal, s: 0.0, root: r.position, loose: 0.0, id: k as u32 };
            let (length, layer) = ((g.length)(&a), (g.layer)(&a));
            let mut d = (r.normal * g.start + (g.flow)(&a)).normalize_or(r.normal);
            let mut path = vec![a.at];
            let mut above = 0.0;
            while a.s < length && !(g.stop)(a.at) && path.len() < 400 {
                let mut t = (g.flow)(&a);
                let into = t.dot(a.normal);
                if into < 0.0 && above < layer + 0.005 {
                    t -= a.normal * into;
                } else if g.hug && into > 0.0 {
                    // Only on top: below its widest part hair leaves the head.
                    t -= a.normal * (into * smoothstep(0.05, 0.45, a.normal.y));
                }
                d = (d * g.stiffness + t.normalize_or(d) * (1.0 - g.stiffness)).normalize_or(d);
                let step = g.step.min(length - a.s).max(1e-4);
                let next = a.at + d * step;
                let (far, normal) = field.sample(next);
                let want = layer * smoothstep(0.0, 0.022, a.s + step) + 6e-4;
                let push = (want - far).clamp(0.0, 0.004);
                above = far + push;
                let loose = if g.hug { smoothstep(0.003, 0.016, above - layer) } else { 0.0 };
                a = Sprout { at: next + normal * push, normal, s: a.s + step, loose, ..a };
                path.push(a.at);
            }
            if path.len() < 2 {
                path.push(r.position + r.normal * 0.002);
            }
            resample(&path, super::strands::length(&path), per)
        })
        .collect();
    guides(roots, per, lines.concat())
}

fn guides(roots: &[Root], per: usize, points: Vec<Vec3>) -> Guides {
    Guides {
        per,
        root: roots.iter().map(|r| r.triangle).collect(),
        bary: roots.iter().map(|r| r.bary).collect(),
        points,
        paint: vec![[1.0; PAINTS]; roots.len()],
    }
}

fn group(id: &str, name: &str, area: Area, attach: Attach, guides: Guides, shape: Shape) -> Group {
    Group {
        id: id.into(),
        name: name.into(),
        area,
        style: String::new(),
        visible: true,
        seed: 1,
        attach,
        direct: false,
        weave: Weave::None,
        simulate: attach != Attach::Skin,
        shape,
        material: Material::default(),
        physics: Physics::default(),
        guides: Arc::new(guides),
    }
}

fn scalp(guides: Guides, attach: Attach, shape: Shape) -> Group {
    group("hair", "Hair", Area::Scalp, attach, guides, shape)
}

fn roots(model: &Model, area: Area, count: usize, seed: u32) -> Vec<Root> {
    scatter(model, &area.mask(model), count, seed).0
}

/// Hair leaves the part sideways and then falls.
fn parted(a: &Sprout, part: f32, back: f32) -> Vec3 {
    let q = a.at;
    let top = smoothstep(0.350, 0.392, q.y) * (1.0 - a.loose);
    let away = if a.root.x > part { 1.0 } else { -1.0 };
    // Hair at the front crosses the forehead first and falls beside the face.
    let face = smoothstep(0.040, 0.075, q.z) * smoothstep(0.075, 0.050, away * q.x);
    mix(v(0.0, -1.0, -0.10), v(away, -0.15, -back), top) + v(away * 2.6, 0.0, -0.4) * face
}

fn buzz(m: &Model) -> Vec<Group> {
    let r = roots(m, Area::Scalp, 260, 31);
    let g = grow(
        m,
        &r,
        4,
        Growth {
            flow: |a: &Sprout| a.normal * 0.7 + v(0.0, -0.55, 0.5 * smoothstep(0.33, 0.39, a.at.y)),
            length: |_: &Sprout| 0.0055,
            layer: |_: &Sprout| 0.0015,
            stop: never,
            start: 0.9,
            stiffness: 0.72,
            step: 0.0012,
            hug: false,
        },
    );
    vec![scalp(
        g,
        Attach::Skin,
        Shape {
            density: 1.4,
            volume: 0.0,
            clump: 0.0,
            frizz: 0.2,
            flyaways: 0.0,
            length_variation: 0.4,
            taper: 0.3,
            thickness: 0.06,
            ..Default::default()
        },
    )]
}

fn crop(m: &Model) -> Vec<Group> {
    let r = roots(m, Area::Scalp, 420, 32);
    let top = |p: Vec3| smoothstep(0.338, 0.372, p.y);
    let g = grow(
        m,
        &r,
        8,
        Growth {
            flow: |a: &Sprout| {
                let t = top(a.root);
                let swirl = 0.42 * gaussian(32, a.id, 0);
                // Combed forward, with a fringe that turns down over the forehead.
                let drop = 0.75 * smoothstep(0.070, 0.115, a.at.z);
                mix(v(0.0, -1.0, 0.10), v(0.25 + swirl, -0.05 - drop, 0.9), t) + a.normal * (0.20 * t * (1.0 - drop) + 0.08)
            },
            length: |a: &Sprout| 0.009 + top(a.root) * (0.022 + 0.011 * unit(32, a.id, 1)),
            layer: |a: &Sprout| 0.0025 + 0.008 * top(a.root) * unit(32, a.id, 2),
            stop: never,
            start: 0.7,
            stiffness: 0.78,
            step: 0.002,
            hug: true,
        },
    );
    vec![scalp(
        g,
        Attach::Guides,
        Shape { density: 1.15, volume: 3.0, clump: 0.62, clump_size: 7.0, frizz: 0.3, length_variation: 0.35, ..Default::default() },
    )]
}

fn side_part(m: &Model) -> Vec<Group> {
    let r = roots(m, Area::Scalp, 460, 33);
    let top = |p: Vec3| smoothstep(0.330, 0.362, p.y + if p.x < 0.03 { 0.012 } else { 0.0 });
    let g = grow(
        m,
        &r,
        11,
        Growth {
            flow: |a: &Sprout| {
                let away = if a.root.x > 0.034 { 1.0 } else { -1.0 };
                let lift = if away < 0.0 { 0.55 } else { 0.05 } * (-a.s / 0.020).exp();
                // Past the side of the head there is nothing left to lie on.
                let side = smoothstep(0.040, 0.066, away * a.at.x);
                mix(v(0.0, -1.0, -0.45), v(away * 0.9, -0.10 + lift, -0.55), top(a.root) * (1.0 - a.loose.max(side)))
            },
            length: |a: &Sprout| {
                // Ends on the short hair at the side instead of hanging over it.
                let away = if a.root.x > 0.034 { 1.0 } else { -1.0 };
                let room = ((0.072 - away * a.root.x) / 0.8).max(0.008);
                0.014 + top(a.root) * (0.058 + 0.014 * unit(33, a.id, 0)).min(room)
            },
            layer: |a: &Sprout| 0.0022 + top(a.root) * (0.003 + 0.006 * unit(33, a.id, 1)),
            stop: never,
            start: 0.8,
            stiffness: 0.75,
            step: 0.0025,
            hug: true,
        },
    );
    let mut out = scalp(
        g,
        Attach::Guides,
        Shape { density: 1.15, volume: 3.5, clump: 0.5, clump_size: 9.0, frizz: 0.12, length_variation: 0.2, ..Default::default() },
    );
    out.physics = Physics { hold: 0.45, ..Default::default() };
    vec![out]
}

fn slick_back(m: &Model) -> Vec<Group> {
    let r = roots(m, Area::Scalp, 420, 38);
    let g = grow(
        m,
        &r,
        11,
        Growth {
            flow: |a: &Sprout| {
                let side = smoothstep(0.045, 0.075, a.at.x.abs());
                let back = v(0.0, 0.05 - 0.45 * side - 0.7 * smoothstep(-0.03, -0.09, a.at.z), -1.0);
                mix(back, v(0.0, -1.0, -0.1), a.loose)
            },
            length: |a: &Sprout| 0.030 + 0.065 * smoothstep(0.0, 0.05, rise(a.root)),
            layer: |a: &Sprout| 0.0018 + 0.005 * unit(38, a.id, 1) * smoothstep(0.33, 0.38, a.root.y),
            stop: never,
            start: 0.7,
            stiffness: 0.7,
            step: 0.0025,
            hug: true,
        },
    );
    let mut out = scalp(
        g,
        Attach::Guides,
        Shape { density: 1.2, volume: 2.0, clump: 0.7, clump_size: 7.0, frizz: 0.05, flyaways: 0.02, ..Default::default() },
    );
    out.material.wetness = 0.35;
    out.physics.hold = 0.7;
    vec![out]
}

fn bob(m: &Model) -> Vec<Group> {
    let r = roots(m, Area::Scalp, 440, 34);
    let g = grow(
        m,
        &r,
        14,
        Growth {
            flow: |a: &Sprout| {
                let q = a.at;
                let tuck = v(-q.x.signum() * 0.75, 0.0, -0.1) * smoothstep(0.245, 0.205, q.y);
                parted(a, 0.022, 0.18) + tuck
            },
            length: |_: &Sprout| 0.34,
            layer: |a: &Sprout| 0.0030 + 0.009 * smoothstep(0.24, 0.40, a.root.y) * (0.45 + 0.55 * unit(34, a.id, 0)),
            stop: |q: Vec3| q.y < 0.203 + 0.012 * smoothstep(0.02, -0.07, q.z),
            start: 0.55,
            stiffness: 0.72,
            step: 0.004,
            hug: true,
        },
    );
    vec![scalp(
        g,
        Attach::Guides,
        Shape { density: 1.1, volume: 5.0, clump: 0.42, clump_size: 10.0, frizz: 0.12, length_variation: 0.05, ..Default::default() },
    )]
}

fn fall(m: &Model, count: usize, per: usize, seed: u32, part: f32, layer: f32) -> Guides {
    let r = roots(m, Area::Scalp, count, seed);
    let cut = |q: Vec3| q.y < 0.052 + 0.022 * smoothstep(0.02, 0.09, q.z);
    grow(
        m,
        &r,
        per,
        Growth {
            flow: |a: &Sprout| {
                let q = a.at;
                let gather = if q.x.abs() > 0.095 { v(-q.x.signum() * 0.35, 0.0, 0.0) } else { Vec3::ZERO };
                parted(a, part, 0.10) + gather
            },
            length: |a: &Sprout| 0.42 + 0.04 * unit(seed, a.id, 1),
            layer: |a: &Sprout| 0.0035 + layer * smoothstep(0.24, 0.40, a.root.y) * (0.4 + 0.6 * unit(seed, a.id, 0)),
            stop: cut,
            start: 0.55,
            stiffness: 0.72,
            step: 0.004,
            hug: true,
        },
    )
}

fn straight(m: &Model) -> Vec<Group> {
    let g = fall(m, 460, 16, 39, 0.003, 0.007);
    vec![scalp(
        g,
        Attach::Guides,
        Shape {
            density: 1.15,
            volume: 5.0,
            clump: 0.38,
            clump_size: 11.0,
            frizz: 0.08,
            flyaways: 0.06,
            length_variation: 0.12,
            ..Default::default()
        },
    )]
}

fn waves(m: &Model) -> Vec<Group> {
    let g = fall(m, 460, 16, 35, 0.003, 0.010);
    let shape = Shape {
        density: 1.1,
        volume: 8.0,
        clump: 0.55,
        clump_size: 14.0,
        curl: 0.8,
        curl_diameter: 14.0,
        curl_pitch: 78.0,
        curl_start: 0.22,
        curl_flatness: 0.45,
        curl_lock: 0.86,
        frizz: 0.22,
        length_variation: 0.18,
        ..Default::default()
    };
    vec![scalp(g, Attach::Guides, shape)]
}

fn ringlets(m: &Model) -> Vec<Group> {
    let g = fall(m, 420, 16, 40, 0.003, 0.016);
    let shape = Shape {
        density: 1.0,
        volume: 9.0,
        clump: 1.0,
        clump_size: 22.0,
        curl: 1.0,
        curl_diameter: 18.0,
        curl_pitch: 40.0,
        curl_start: 0.10,
        curl_lock: 0.98,
        frizz: 0.10,
        flyaways: 0.06,
        length_variation: 0.25,
        length: 0.85,
        ..Default::default()
    };
    let mut out = scalp(g, Attach::Guides, shape);
    out.physics = Physics { bounce: 0.8, body: 0.7, ..Default::default() };
    vec![out]
}

const LOW_KNOT: Vec3 = Vec3::new(0.0, 0.298, -0.116);
const HIGH_KNOT: Vec3 = Vec3::new(0.0, 0.352, -0.118);

/// Hair combed from the hairline to a tie.
fn pulled(m: &Model, knot: Vec3, seed: u32) -> Group {
    let r = roots(m, Area::Scalp, 380, seed);
    let g = grow(
        m,
        &r,
        12,
        Growth {
            flow: |a: &Sprout| (knot - a.at).normalize_or(Vec3::NEG_Z) + v(0.0, 0.10, -0.10),
            length: |_: &Sprout| 0.30,
            layer: |a: &Sprout| 0.0018 + 0.0035 * unit(seed, a.id, 0) * smoothstep(0.23, 0.38, a.root.y),
            stop: |q: Vec3| q.distance(knot) < 0.014,
            start: 0.15,
            stiffness: 0.6,
            step: 0.004,
            hug: false,
        },
    );
    let mut out = scalp(
        g,
        Attach::Guides,
        Shape {
            density: 1.1,
            volume: 1.5,
            clump: 0.3,
            clump_size: 8.0,
            frizz: 0.06,
            flyaways: 0.05,
            length_variation: 0.0,
            ..Default::default()
        },
    );
    out.simulate = false;
    out
}

/// A skin triangle behind the head that carries tied hair.
fn anchor(m: &Model, at: Vec3) -> Root {
    let center = |t: &[u16; 3]| t.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / 3.0;
    let skin = m.triangles.iter().enumerate().filter(|(k, _)| m.is_skin(*k)).map(|(_, t)| t);
    let t = *skin.min_by(|a, b| center(a).distance_squared(at).total_cmp(&center(b).distance_squared(at))).expect("the model has skin");
    Root { triangle: t, bary: [1.0 / 3.0; 3], position: at, normal: Vec3::NEG_Z }
}

fn tail(m: &Model, knot: Vec3, out: f32, seed: u32, count: usize, radius: f32, end: f32) -> Guides {
    let base = anchor(m, knot);
    let ring: Vec<Root> = (0..count)
        .map(|k| {
            let (a, r) = (k as f32 * 2.39996, radius * ((k as f32 + 0.5) / count as f32).sqrt());
            Root { position: knot + v(a.cos() * r, a.sin() * r, 0.0), ..base }
        })
        .collect();
    let per = 16;
    let lines = ring.iter().enumerate().flat_map(|(k, r)| {
        let field = m.skin_field();
        let spread = (r.position - knot) * 1.6;
        let mut path = vec![r.position];
        let mut d = v(0.0, out, -1.0).normalize();
        let mut q = r.position;
        while q.y > end + 0.02 * unit(seed, k as u32, 0) && path.len() < 200 {
            let s = path.len() as f32 * 0.004;
            let fan = spread * (22.0 * smoothstep(0.0, 0.05, s) * smoothstep(0.16, 0.05, s));
            d = (d * 0.88 + (v(0.0, -1.0, 0.03) + fan) * 0.12).normalize();
            q = field.clear(q + d * 0.004, 0.004);
            path.push(q);
        }
        resample(&path, super::strands::length(&path), per)
    });
    let points = lines.collect();
    guides(&ring, per, points)
}

fn tied(name: &str, guides: Guides, shape: Shape) -> Group {
    group("tail", name, Area::Scalp, Attach::Tie, guides, shape)
}

fn ponytail(m: &Model) -> Vec<Group> {
    let g = tail(m, HIGH_KNOT, 0.35, 41, 40, 0.008, 0.10);
    let shape = Shape {
        density: 0.6,
        volume: 5.0,
        clump: 0.45,
        clump_size: 8.0,
        curl: 0.35,
        curl_diameter: 10.0,
        curl_pitch: 90.0,
        curl_start: 0.35,
        curl_flatness: 0.4,
        frizz: 0.12,
        length_variation: 0.25,
        ..Default::default()
    };
    vec![pulled(m, HIGH_KNOT, 41), tied("Tail", g, shape)]
}

fn plait(m: &Model) -> Vec<Group> {
    let g = tail(m, LOW_KNOT, 0.0, 42, 1, 0.0, 0.03);
    let mut braid = tied(
        "Braid",
        g,
        Shape {
            density: 0.3,
            volume: 6.0,
            clump: 0.0,
            frizz: 0.12,
            weave_diameter: 30.0,
            weave_pitch: 62.0,
            length_variation: 0.05,
            ..Default::default()
        },
    );
    braid.weave = Weave::Braid;
    braid.physics.stiffness = 0.6;
    vec![pulled(m, LOW_KNOT, 42), braid]
}

fn bun(m: &Model) -> Vec<Group> {
    let base = anchor(m, LOW_KNOT);
    let per = 14;
    let count = 90;
    let coil = |k: u32| {
        let (around, tilt) = (unit(36, k, 0) * TAU, unit(36, k, 1) * TAU);
        let tube = 0.0135 * (0.35 + 0.65 * unit(36, k, 2)).sqrt();
        let long = 1.8 + 1.0 * unit(36, k, 3);
        (0..per).map(move |i| {
            let t = i as f32 / (per - 1) as f32 * long;
            let (a, b) = (around + t, tilt + t * 1.15);
            let radial = 0.0165 + tube * b.cos();
            LOW_KNOT + v(radial * a.cos(), radial * a.sin(), tube * b.sin() - 0.006)
        })
    };
    let points: Vec<Vec3> = (0..count).flat_map(coil).collect();
    let ring: Vec<Root> = points.chunks_exact(per).map(|c| Root { position: c[0], ..base }).collect();
    let mut knot = tied(
        "Bun",
        guides(&ring, per, points),
        Shape { density: 0.25, volume: 1.8, clump: 0.2, frizz: 0.1, flyaways: 0.05, length_variation: 0.0, ..Default::default() },
    );
    knot.simulate = false;
    vec![pulled(m, LOW_KNOT, 36), knot]
}

/// Hair that stands away from the head and keeps its silhouette round.
fn puff(m: &Model, count: usize, per: usize, seed: u32, long: f32, droop: f32) -> Guides {
    let r = roots(m, Area::Scalp, count, seed);
    grow(
        m,
        &r,
        per,
        Growth {
            flow: |a: &Sprout| {
                let away = (a.at - v(0.0, 0.315, 0.010)).normalize_or(Vec3::Y);
                away + v(0.0, 0.08 - droop * (a.s / long), 0.0) + drift(seed, a.id, a.s / 0.02) * 0.25
            },
            length: |a: &Sprout| long * (0.45 + 0.55 * smoothstep(0.0, 0.030, rise(a.root))) * (0.92 + 0.16 * unit(seed, a.id, 0)),
            layer: |_: &Sprout| 0.0008,
            stop: never,
            start: 1.0,
            stiffness: 0.8,
            step: 0.003,
            hug: false,
        },
    )
}

fn curls(m: &Model) -> Vec<Group> {
    let g = puff(m, 420, 10, 37, 0.062, 1.5);
    let shape = Shape {
        density: 1.0,
        volume: 4.0,
        clump: 1.0,
        clump_size: 11.0,
        curl: 1.0,
        curl_diameter: 10.0,
        curl_pitch: 16.0,
        curl_start: 0.0,
        curl_lock: 0.97,
        curl_breaks: 0.15,
        frizz: 0.15,
        flyaways: 0.06,
        length_variation: 0.3,
        ..Default::default()
    };
    let mut out = scalp(g, Attach::Guides, shape);
    out.physics = Physics { bounce: 0.75, hold: 0.45, body: 0.8, ..Default::default() };
    vec![out]
}

fn coils(m: &Model) -> Vec<Group> {
    let g = puff(m, 360, 8, 43, 0.044, 0.1);
    let shape = Shape {
        density: 1.25,
        volume: 2.0,
        clump: 0.62,
        clump_size: 5.0,
        curl: 1.0,
        curl_diameter: 4.2,
        curl_pitch: 5.0,
        curl_start: 0.0,
        curl_lock: 0.7,
        curl_breaks: 0.6,
        frizz: 0.6,
        flyaways: 0.1,
        length_variation: 0.25,
        thickness: 0.06,
        ..Default::default()
    };
    let mut out = scalp(g, Attach::Guides, shape);
    out.physics = Physics { bounce: 0.6, hold: 0.7, body: 1.0, ..Default::default() };
    vec![out]
}

/// Sections that each fall as one braid or lock.
fn sections(m: &Model, count: usize, seed: u32, shape: Shape, weave: Weave) -> Vec<Group> {
    let mut out = scalp(fall(m, count, 16, seed, 0.003, 0.012), Attach::Guides, shape);
    out.weave = weave;
    out.physics = Physics { stiffness: 0.6, friction: 0.25, ..Default::default() };
    vec![out]
}

fn box_braids(m: &Model) -> Vec<Group> {
    sections(
        m,
        150,
        44,
        Shape {
            density: 1.1,
            volume: 0.0,
            clump: 0.0,
            frizz: 0.12,
            flyaways: 0.03,
            weave_diameter: 8.5,
            weave_pitch: 26.0,
            length_variation: 0.04,
            ..Default::default()
        },
        Weave::Braid,
    )
}

fn locs(m: &Model) -> Vec<Group> {
    sections(
        m,
        150,
        45,
        Shape {
            density: 1.1,
            volume: 0.0,
            clump: 0.0,
            frizz: 0.5,
            flyaways: 0.1,
            weave_diameter: 8.0,
            weave_pitch: 30.0,
            length_variation: 0.06,
            length: 0.8,
            ..Default::default()
        },
        Weave::Loc,
    )
}

/// Brows and lashes shipped with the head model.
fn authored(m: &Model, id: &str) -> Vec<Group> {
    let Some(s) = m.strands.iter().find(|s| s.info.id == id) else {
        return Vec::new();
    };
    let per = s.info.points;
    // The lashes of the head model are longer than natural ones.
    let size = if s.info.kind == "lashes" { 0.72 } else { 1.0 };
    let root = |k: usize| (0..3).map(|i| m.positions[s.root[k][i] as usize] * s.bary[k][i]).sum::<Vec3>();
    let points = (0..s.root.len()).flat_map(|k| {
        let (at, frame) = (root(k), root_frame(s.root[k].map(|v| m.positions[v as usize])));
        s.offset[k * per..(k + 1) * per].iter().map(move |o| at + frame * Vec3::from(*o) * size)
    });
    let guides =
        Guides { per, points: points.collect(), root: s.root.clone(), bary: s.bary.clone(), paint: vec![[1.0; PAINTS]; s.root.len()] };
    let mean = s.width.iter().sum::<f32>() / s.width.len().max(1) as f32;
    let (area, name) = if s.info.kind == "lashes" { (Area::Lashes, "Lashes") } else { (Area::Brows, "Brows") };
    let shape = Shape {
        thickness: mean * 2e3,
        taper: 0.9,
        volume: 0.0,
        clump: 0.0,
        frizz: 0.0,
        flyaways: 0.0,
        length_variation: 0.0,
        ..Default::default()
    };
    let mut out = group(area.id(), name, area, Attach::Skin, guides, shape);
    out.direct = true;
    out.material = Material { melanin: 0.97, redness: 0.1, color_variation: 0.2, ..Default::default() };
    vec![out]
}

#[allow(clippy::too_many_arguments)]
fn facial(
    m: &Model,
    id: &str,
    name: &str,
    area: Area,
    count: usize,
    per: usize,
    attach: Attach,
    long: impl Fn(Vec3) -> f32 + Sync,
    shape: Shape,
) -> Group {
    let r = roots(m, area, count, 50);
    let g = grow(
        m,
        &r,
        per,
        Growth {
            flow: |a: &Sprout| {
                let q = a.root;
                // Whiskers part under the nose and sweep towards the chin.
                let side = q.x.signum() * smoothstep(0.0, 0.012, q.x.abs()) * smoothstep(0.222, 0.240, q.y);
                let chin = smoothstep(0.05, 0.10, q.z);
                v(side * 0.75, -1.0, 0.35 * chin) + a.normal * 0.45 * (-a.s / 0.012).exp()
            },
            length: |a: &Sprout| long(a.root) * (0.85 + 0.3 * unit(50, a.id, 0)),
            layer: |a: &Sprout| 0.0006 + 0.35 * long(a.root).min(0.02) * unit(50, a.id, 1),
            stop: never,
            start: 0.8,
            stiffness: 0.7,
            step: 0.0012,
            hug: false,
        },
    );
    group(id, name, area, attach, g, shape)
}

fn whiskers() -> Shape {
    Shape {
        thickness: 0.11,
        taper: 0.45,
        volume: 1.0,
        clump: 0.3,
        clump_size: 5.0,
        frizz: 0.4,
        flyaways: 0.12,
        length_variation: 0.4,
        ..Default::default()
    }
}

fn mustache(m: &Model) -> Vec<Group> {
    vec![facial(m, "mustache", "Mustache", Area::Mustache, 160, 6, Attach::Skin, |_| 0.0105, Shape { clump: 0.4, ..whiskers() })]
}

fn stubble(m: &Model) -> Vec<Group> {
    let shape = Shape { density: 1.0, volume: 0.0, clump: 0.0, frizz: 0.1, flyaways: 0.0, taper: 0.1, ..whiskers() };
    let lower = facial(m, "beard", "Stubble", Area::Beard, 260, 4, Attach::Skin, |_| 0.0016, shape);
    let upper = facial(m, "mustache", "Upper lip stubble", Area::Mustache, 90, 4, Attach::Skin, |_| 0.0016, shape);
    vec![lower, upper]
}

fn chin(p: Vec3) -> f32 {
    smoothstep(0.045, 0.105, p.z) * smoothstep(0.235, 0.205, p.y)
}

fn short_beard(m: &Model) -> Vec<Group> {
    let shape = Shape { density: 1.2, ..whiskers() };
    vec![
        facial(m, "beard", "Beard", Area::Beard, 320, 6, Attach::Skin, |p| 0.006 + 0.006 * chin(p), shape),
        facial(m, "mustache", "Mustache", Area::Mustache, 160, 6, Attach::Skin, |_| 0.0085, Shape { clump: 0.4, ..whiskers() }),
    ]
}

fn full_beard(m: &Model) -> Vec<Group> {
    let shape = Shape {
        density: 1.4,
        volume: 5.0,
        clump: 0.5,
        clump_size: 8.0,
        curl: 0.45,
        curl_diameter: 5.0,
        curl_pitch: 28.0,
        curl_start: 0.05,
        curl_lock: 0.6,
        frizz: 0.6,
        ..whiskers()
    };
    vec![
        facial(m, "beard", "Beard", Area::Beard, 360, 10, Attach::Guides, |p| 0.014 + 0.044 * chin(p), shape),
        facial(m, "mustache", "Mustache", Area::Mustache, 160, 7, Attach::Skin, |_| 0.0155, Shape { clump: 0.5, ..whiskers() }),
    ]
}

fn sideburns(m: &Model) -> Vec<Group> {
    vec![facial(m, "sideburns", "Sideburns", Area::Sideburns, 90, 6, Attach::Skin, |_| 0.009, whiskers())]
}

#[allow(clippy::too_many_arguments)]
fn down(m: &Model, id: &str, name: &str, area: Area, count: usize, long: f32, lift: f32, shape: Shape) -> Group {
    let r = roots(m, area, count, 60);
    let g = grow(
        m,
        &r,
        5,
        Growth {
            flow: |a: &Sprout| {
                let q = a.at;
                // Lies back over the head and down the body.
                let back = smoothstep(0.22, 0.34, q.y);
                let away = v(q.x * 5.0, 0.0, 0.0);
                mix(v(0.0, -1.0, 0.0), v(0.0, 0.35, -1.0), back) + away + a.normal * lift
            },
            length: |a: &Sprout| long * (0.8 + 0.4 * unit(60, a.id, 0)),
            layer: |_: &Sprout| long * 0.12,
            stop: never,
            start: 0.7,
            stiffness: 0.7,
            step: (long / 8.0).max(4e-4),
            hug: false,
        },
    );
    let mut out = group(id, name, area, Attach::Skin, g, shape);
    out.simulate = false;
    out
}

fn peach_fuzz(m: &Model) -> Vec<Group> {
    let shape = Shape {
        density: 1.0,
        thickness: 0.016,
        taper: 0.8,
        volume: 0.0,
        clump: 0.0,
        frizz: 0.4,
        flyaways: 0.0,
        length_variation: 0.6,
        ..Default::default()
    };
    let mut g = down(m, "fuzz", "Peach fuzz", Area::Face, 420, 0.0022, 0.55, shape);
    g.material = Material { melanin: 0.12, redness: 0.2, color_variation: 0.3, ..Default::default() };
    vec![g]
}

fn body_hair(m: &Model) -> Vec<Group> {
    let shape = Shape {
        density: 0.7,
        thickness: 0.05,
        volume: 0.0,
        clump: 0.1,
        frizz: 0.8,
        curl: 0.5,
        curl_diameter: 5.0,
        curl_pitch: 18.0,
        curl_lock: 0.0,
        flyaways: 0.0,
        length_variation: 0.7,
        ..Default::default()
    };
    vec![down(m, "body", "Body hair", Area::Body, 320, 0.014, 0.5, shape)]
}

fn fur(m: &Model, long: f32) -> Vec<Group> {
    let shape = Shape {
        density: 1.0,
        thickness: 0.045,
        taper: 0.9,
        volume: 60.0 * long,
        clump: 0.55,
        clump_size: 6.0 + 180.0 * long,
        frizz: 0.25,
        flyaways: 0.1,
        length_variation: 0.55,
        ..Default::default()
    };
    let mut g = down(m, "fur", "Fur", Area::Pelt, 1400, long, 0.45, shape);
    g.material = Material {
        melanin: 0.45,
        redness: 0.55,
        color_variation: 0.7,
        root_shade: 0.4,
        tip_fade: 0.3,
        roughness: 0.4,
        ..Default::default()
    };
    vec![g]
}
