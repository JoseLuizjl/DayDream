//! Changes to a character's hair.

use std::sync::Arc;

use glam::{EulerRot, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::brush::{GroomBrush, GroomTool, Reach, dab};
use super::carry::{carry, uncarry};
use super::field::Field;
use super::sim::{Air, Placement, Sim};
use super::strands::shaped;
use super::styles::{self, copy_color};
use super::{Area, Groom, Group};
use crate::error::{Error, Result, check_range};
use crate::model::Model;
use crate::sculpt::Target;

/// The head that hair sits on.
pub struct Ground<'a> {
    pub model: &'a Model,
    pub posed: &'a [Vec3],
    pub field: &'a Field,
}

/// A groom stroke that does not depend on a camera.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GroomStroke {
    #[serde(flatten)]
    pub brush: GroomBrush,
    /// A rig handle, or a point in millimeters, which can lie away from the
    /// skin to reach the lengths.
    pub at: Target,
    /// Comb and part only: movement of the brush in millimeters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub displacement: Option<[f32; 3]>,
    /// How many times the brush is applied along the way, 1 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
}

/// Replace the hair of every area the style covers. Color carries over.
pub fn set_style(model: &Model, groom: &mut Groom, style: &str) -> Result<()> {
    let mut groups = styles::make(model, style)?;
    let areas: Vec<Area> = groups.iter().map(|g| g.area).collect();
    recolor(groom, &mut groups);
    groom.groups.retain(|g| !areas.contains(&g.area));
    add_all(groom, groups)
}

/// Add a style on top of the present hair.
pub fn add_style(model: &Model, groom: &mut Groom, style: &str) -> Result<()> {
    let mut groups = styles::make(model, style)?;
    recolor(groom, &mut groups);
    add_all(groom, groups)
}

fn add_all(groom: &mut Groom, groups: Vec<Group>) -> Result<()> {
    groups.into_iter().try_for_each(|g| groom.insert(g))?;
    groom.groups.sort_by_key(|g| g.area);
    Ok(())
}

/// Give new hair the color of what it replaces or grows next to.
fn recolor(groom: &Groom, groups: &mut [Group]) {
    let pigmented = [Area::Scalp, Area::Brows, Area::Beard, Area::Mustache, Area::Sideburns];
    for g in groups.iter_mut() {
        let near = pigmented.iter().filter(|_| pigmented.contains(&g.area)).flat_map(|a| groom.in_area(*a));
        if let Some(from) = groom.in_area(g.area).chain(near).next() {
            copy_color(&mut g.material, &from.material);
        }
    }
}

/// Grow the guides of a group again, dropping grooming but not settings.
pub fn regrow(model: &Model, group: &mut Group) -> Result<()> {
    let base = group.id.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    let fresh = styles::make(model, &group.style)?;
    let found = fresh.iter().find(|g| g.id == base || g.area == group.area);
    group.guides = found.ok_or_else(|| Error::Invalid(format!("{} has no preset to return to", group.name)))?.guides.clone();
    Ok(())
}

/// Brushes work on what is seen, so the length setting moves into the guides.
fn bake_length(group: &mut Group) {
    if group.shape.length != 1.0 {
        group.guides = Arc::new(shaped(group));
        group.shape.length = 1.0;
    }
}

/// Apply one dab to a group. Returns whether it touched any guide.
pub fn stroke(ground: &Ground, group: &mut Group, brush: &GroomBrush, reach: Reach, drag: Vec3) -> bool {
    bake_length(group);
    let mut guides = group.guides.as_ref().clone();
    let before = carry(ground.model, &guides, group.attach, ground.posed);
    let mut after = before.clone();
    if !dab(guides.per, &mut guides.paint, &mut after, brush, reach, drag, ground.field) {
        return false;
    }
    uncarry(ground.model, &mut guides, group.attach, ground.posed, &before, &after);
    group.guides = Arc::new(guides);
    true
}

/// Run a scripted stroke on several groups.
pub fn scripted(ground: &Ground, groom: &mut Groom, groups: &[usize], s: &GroomStroke) -> Result<()> {
    s.brush.validate()?;
    let from = match &s.at {
        Target::Handle { .. } => ground.posed[s.at.vertex(ground.model, ground.posed)?],
        Target::Point { point } => Vec3::from(*point) * 1e-3,
    };
    if !from.is_finite() || from.length() > 1.0 {
        return Err(Error::Invalid("the point must be within 1000 mm of the origin".into()));
    }
    let moves = matches!(s.brush.tool, GroomTool::Comb | GroomTool::Part);
    let by = match s.displacement {
        Some(d) if moves => Vec3::from(d) * 1e-3,
        None if !moves => Vec3::ZERO,
        Some(_) => {
            return Err(Error::Invalid("only comb and part take a displacement".into()));
        }
        None => return Err(Error::Invalid("comb and part need a displacement".into())),
    };
    if !by.is_finite() || by.length() > 0.4 {
        return Err(Error::Invalid("displacement must be at most 400 mm".into()));
    }
    let repeat = s.repeat.unwrap_or(if s.brush.tool == GroomTool::Cut { 1 } else { 10 });
    if !(1..=100).contains(&repeat) {
        return Err(Error::Invalid("repeat must be between 1 and 100".into()));
    }
    let step = by / repeat as f32;
    let mut touched = false;
    for k in 0..repeat {
        let at = Reach::Ball(from + step * k as f32);
        for g in groups {
            touched |= stroke(ground, &mut groom.groups[*g], &s.brush, at, step);
        }
    }
    if touched { Ok(()) } else { Err(Error::Invalid("the brush did not reach any hair; use a larger radius or another point".into())) }
}

/// How hair is left to fall before its shape is kept.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settle {
    /// Simulated time, 0.1 to 8 seconds.
    pub seconds: f32,
    /// Head orientation meanwhile as pitch, yaw and roll in degrees. Positive
    /// pitch looks down.
    pub lean: [f32; 3],
    /// Wind speed in meters per second.
    pub wind: f32,
    /// 0 blows towards the face, 90 from the character's left.
    pub wind_direction: f32,
}

impl Default for Settle {
    fn default() -> Self {
        Self { seconds: 2.0, lean: [0.0; 3], wind: 0.0, wind_direction: 0.0 }
    }
}

/// Let groups hang with their full weight and make where they end up their new
/// groomed shape.
pub fn settle(ground: &Ground, groom: &mut Groom, groups: &[usize], s: &Settle) -> Result<()> {
    check_range("seconds", s.seconds, 0.1, 8.0)?;
    s.lean.iter().try_for_each(|a| check_range("lean", *a, -90.0, 90.0).map(drop))?;
    check_range("wind", s.wind, 0.0, MAX_WIND)?;
    check_range("wind_direction", s.wind_direction, -360.0, 360.0)?;
    let [pitch, yaw, roll] = s.lean.map(f32::to_radians);
    let lean = Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll);
    let air = Air { speed: s.wind, direction: s.wind_direction };
    let place = move |t: f32| Placement { turn: Quat::IDENTITY.slerp(lean, (t / 0.8).min(1.0)), shift: Vec3::ZERO };
    let mut moved = false;
    for g in groups {
        let group = &mut groom.groups[*g];
        if !group.moves() {
            continue;
        }
        moved = true;
        let guides = shaped(group);
        let rest = carry(ground.model, &guides, group.attach, ground.posed);
        let mut sim = Sim::new(group, guides.per, rest, ground.field);
        sim.release();
        for _ in 0..(s.seconds * 60.0) as usize {
            sim.step(1.0 / 60.0, &place, air, ground.field, false);
        }
        keep(ground, group, sim.points());
    }
    if moved { Ok(()) } else { Err(Error::Invalid("none of these groups moves; turn simulation on for a group carried by guides".into())) }
}

/// Make `points`, given on the current head, the groomed shape.
pub fn keep(ground: &Ground, group: &mut Group, points: &[Vec3]) {
    bake_length(group);
    let mut guides = group.guides.as_ref().clone();
    let before = carry(ground.model, &guides, group.attach, ground.posed);
    if before.len() == points.len() && points.iter().all(|p| p.is_finite()) {
        uncarry(ground.model, &mut guides, group.attach, ground.posed, &before, points);
        group.guides = Arc::new(guides);
    }
}

pub const MAX_WIND: f32 = 20.0;
