//! Every edit a client can make. The interface and MCP both speak this type.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::appearance::AppearancePatch;
use crate::document::{Configuration, Document, Expression, Identity, Sculpt};
use crate::error::{Error, Result, check_range};
use crate::evaluate::Evaluator;
use crate::expression::{self, GAZE_PITCH, GAZE_YAW};
use crate::groom::edit::{self, GroomStroke, Ground, Settle};
use crate::groom::field::Field;
use crate::groom::{Groom, GroupPatch, styles};
use crate::model::{Model, Side};
use crate::sculpt::{self, Stroke, Surface, Tool, limit};
use crate::solver::{self, Goal};

/// One value for both sides, or a different value per side.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SidedValue {
    Both(f32),
    Sides { left: f32, right: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RigTarget {
    /// Reshape the identity.
    #[default]
    Shape,
    /// Solve for the expression that follows the handle.
    Expression,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HandleMove {
    /// Rig handle id, for example `mouth_corner_l`.
    pub handle: String,
    /// Displacement from the current position in millimeters. +x is the
    /// character's left, +y up and +z forward.
    pub displacement: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Replace the character with a preset.
    NewCharacter {
        preset: String,
        #[serde(default)]
        configuration: Option<Configuration>,
        #[serde(default)]
        name: Option<String>,
    },
    Rename {
        name: String,
    },
    /// Change how much of the bust is present. Facial edits are kept.
    SetConfiguration {
        configuration: Configuration,
    },
    /// Set named shape parameters, each from -1 to 1.
    SetParameters {
        values: BTreeMap<String, SidedValue>,
    },
    /// Reset parameters and handles, optionally only those of one group.
    ResetShape {
        #[serde(default)]
        group: Option<String>,
    },
    /// Mix preset faces by weight. Named parameters are kept.
    BlendPresets {
        weights: BTreeMap<String, f32>,
    },
    /// Vary the underlying face reproducibly.
    Randomize {
        seed: u32,
        /// 0 keeps the face, 1 is a strong variation.
        amount: f32,
    },
    MoveHandles {
        moves: Vec<HandleMove>,
        #[serde(default)]
        target: RigTarget,
        #[serde(default)]
        symmetric: bool,
    },
    /// Set expression weights from 0 to 1. A name without `_l` or `_r` sets
    /// both sides.
    SetExpression {
        weights: BTreeMap<String, f32>,
        /// Clear every other weight first.
        #[serde(default)]
        replace: bool,
    },
    ApplyExpressionPreset {
        preset: String,
        #[serde(default = "one")]
        intensity: f32,
    },
    /// Gaze in degrees: yaw to the character's left, pitch up.
    SetGaze {
        yaw: f32,
        pitch: f32,
    },
    ResetExpression,
    Sculpt {
        strokes: Vec<Stroke>,
    },
    /// Fade or hide the sculpt without losing it.
    SetSculptLayer {
        #[serde(default)]
        enabled: Option<bool>,
        #[serde(default)]
        strength: Option<f32>,
    },
    /// Remove sculpting, optionally only from one region.
    ClearSculpt {
        #[serde(default)]
        region: Option<String>,
    },
    SetAppearance {
        changes: AppearancePatch,
    },
    /// Replace the hair of the areas a style covers. Color carries over.
    SetHairstyle {
        style: String,
    },
    /// Add a style on top of the present hair.
    AddHair {
        style: String,
    },
    /// Remove one group, all groups of an area, or "all".
    RemoveHair {
        group: String,
    },
    /// Change settings of one group, of an area, or of "all".
    SetHair {
        group: String,
        changes: GroupPatch,
    },
    /// Comb, cut, grow and shape hair with brush strokes.
    GroomHair {
        group: String,
        strokes: Vec<GroomStroke>,
    },
    /// Let hair fall under gravity and wind and keep the result.
    SettleHair {
        group: String,
        #[serde(flatten)]
        settle: Settle,
    },
    /// Return groomed hair to its preset shape, keeping its settings.
    ResetHair {
        group: String,
    },
}

fn one() -> f32 {
    1.0
}

pub const MAX_NAME: usize = 80;

impl Command {
    /// Undo history label.
    pub fn label(&self) -> String {
        match self {
            Self::NewCharacter { .. } => "New character".into(),
            Self::Rename { .. } => "Rename".into(),
            Self::SetConfiguration { .. } => "Geometry".into(),
            Self::SetParameters { values } => match values.keys().next() {
                Some(only) if values.len() == 1 => only.replace('_', " "),
                _ => "Shape parameters".into(),
            },
            Self::ResetShape { .. } => "Reset shape".into(),
            Self::BlendPresets { .. } => "Blend faces".into(),
            Self::Randomize { .. } => "Vary face".into(),
            Self::MoveHandles { target: RigTarget::Shape, .. } => "Move rig handle".into(),
            Self::MoveHandles { .. } => "Pose rig handle".into(),
            Self::SetExpression { .. } => "Expression".into(),
            Self::ApplyExpressionPreset { preset, .. } => {
                format!("Expression: {}", preset.replace('_', " "))
            }
            Self::SetGaze { .. } => "Gaze".into(),
            Self::ResetExpression => "Reset expression".into(),
            Self::Sculpt { strokes } => match strokes.first() {
                Some(s) => format!("{:?}", s.brush.tool),
                None => "Sculpt".into(),
            },
            Self::SetSculptLayer { .. } => "Sculpt layer".into(),
            Self::ClearSculpt { .. } => "Clear sculpt".into(),
            Self::SetAppearance { .. } => "Appearance".into(),
            Self::SetHairstyle { style } | Self::AddHair { style } => {
                styles::find(style).map_or_else(|_| "Hairstyle".into(), |s| s.label.to_owned())
            }
            Self::RemoveHair { .. } => "Remove hair".into(),
            Self::SetHair { changes, .. } => changes.label(),
            Self::GroomHair { strokes, .. } => match strokes.first() {
                Some(s) => format!("{:?} hair", s.brush.tool),
                None => "Groom hair".into(),
            },
            Self::SettleHair { .. } => "Settle hair".into(),
            Self::ResetHair { .. } => "Reset hair".into(),
        }
    }

    pub(crate) fn apply(&self, model: &Model, doc: &mut Document, eval: &mut Evaluator) -> Result<()> {
        match self {
            Self::NewCharacter { preset, configuration, name } => {
                let next = new_document(model, preset, configuration.unwrap_or(doc.configuration))?;
                *doc = next;
                if let Some(name) = name {
                    doc.name = check_name(name)?;
                }
            }
            Self::Rename { name } => doc.name = check_name(name)?,
            Self::SetConfiguration { configuration } => doc.configuration = *configuration,
            Self::SetParameters { values } => set_parameters(model, doc, values)?,
            Self::ResetShape { group } => reset_shape(model, doc, group.as_deref())?,
            Self::BlendPresets { weights } => blend(model, doc, weights)?,
            Self::Randomize { seed, amount } => {
                check_range("amount", *amount, 0.0, 1.0)?;
                let mut noise = Noise::new(*seed);
                let components = doc.identity.components.iter().zip(&model.identity_names);
                // The leading components carry overall size; vary them less.
                let varied = components.enumerate().map(|(k, (c, name))| {
                    let gain = if name.starts_with("head") { 0.35 + 0.65 * (k as f32 / 12.0).min(1.0) } else { 0.3 };
                    // Some preset faces already lie outside the usual range.
                    let limit = c.abs().max(4.0);
                    (c + noise.gaussian() * 0.6 * amount * gain).clamp(-limit, limit)
                });
                doc.identity.components = Arc::new(varied.collect());
            }
            Self::MoveHandles { moves, target, symmetric } => {
                let start = doc.clone();
                move_handles(model, &start, doc, moves, *target, *symmetric)?;
            }
            Self::SetExpression { weights, replace } => {
                if *replace {
                    doc.expression.weights.clear();
                }
                for (name, value) in weights {
                    check_range(name, *value, 0.0, 1.0)?;
                    for k in expression::resolve(model, name)? {
                        set_weight(&mut doc.expression, &model.expression_names[k], *value);
                    }
                }
            }
            Self::ApplyExpressionPreset { preset, intensity } => {
                doc.expression.weights = expression::preset_weights(model, preset, *intensity)?;
            }
            Self::SetGaze { yaw, pitch } => {
                check_range("yaw", *yaw, -GAZE_YAW, GAZE_YAW)?;
                check_range("pitch", *pitch, -GAZE_PITCH, GAZE_PITCH)?;
                doc.expression.gaze = [*yaw, *pitch];
            }
            Self::ResetExpression => doc.expression = Expression::default(),
            Self::Sculpt { strokes } => {
                if strokes.is_empty() || strokes.len() > 200 {
                    return Err(Error::Invalid("a sculpt edit takes 1 to 200 strokes".into()));
                }
                for s in strokes {
                    eval.update(model, doc);
                    sculpt_stroke(model, doc, eval, s)?;
                }
            }
            Self::SetSculptLayer { enabled, strength } => {
                if let Some(s) = strength {
                    doc.sculpt.strength = check_range("strength", *s, 0.0, 1.0)?;
                }
                doc.sculpt.enabled = enabled.unwrap_or(doc.sculpt.enabled);
            }
            Self::ClearSculpt { region: None } => {
                doc.sculpt.delta = Arc::new(vec![Vec3::ZERO; model.vertex_count()]);
            }
            Self::ClearSculpt { region: Some(region) } => {
                let id = model.region(region)?;
                for (d, r) in Arc::make_mut(&mut doc.sculpt.delta).iter_mut().zip(&model.region) {
                    if *r == id {
                        *d = Vec3::ZERO;
                    }
                }
            }
            Self::SetAppearance { changes } => {
                let mut next = doc.appearance.clone();
                next.apply(changes);
                next.validate(model)?;
                doc.appearance = next;
            }
            Self::SetHairstyle { style } => edit::set_style(model, &mut doc.hair, style)?,
            Self::AddHair { style } => edit::add_style(model, &mut doc.hair, style)?,
            Self::RemoveHair { group } => {
                let gone = doc.hair.select(group)?;
                let mut k = 0;
                doc.hair.groups.retain(|_| {
                    k += 1;
                    !gone.contains(&(k - 1))
                });
            }
            Self::SetHair { group, changes } => {
                let mut next = doc.hair.clone();
                for k in doc.hair.select(group)? {
                    next.groups[k].apply(changes)?;
                }
                doc.hair = next;
            }
            Self::GroomHair { group, strokes } => {
                if strokes.is_empty() || strokes.len() > 200 {
                    return Err(Error::Invalid("a groom edit takes 1 to 200 strokes".into()));
                }
                let groups = doc.hair.select(group)?;
                eval.update(model, doc);
                let field = Field::new(model, &eval.posed);
                let ground = Ground { model, posed: &eval.posed, field: &field };
                strokes.iter().try_for_each(|s| edit::scripted(&ground, &mut doc.hair, &groups, s))?;
            }
            Self::SettleHair { group, settle } => {
                let groups = doc.hair.select(group)?;
                eval.update(model, doc);
                let field = Field::new(model, &eval.posed);
                edit::settle(&Ground { model, posed: &eval.posed, field: &field }, &mut doc.hair, &groups, settle)?;
            }
            Self::ResetHair { group } => {
                for k in doc.hair.select(group)? {
                    edit::regrow(model, &mut doc.hair.groups[k])?;
                }
            }
        }
        Ok(())
    }
}

pub fn new_document(model: &Model, preset: &str, configuration: Configuration) -> Result<Document> {
    let p = model.preset(preset)?;
    Ok(Document {
        name: p.label.clone(),
        configuration,
        identity: Identity { preset: p.id.clone(), components: Arc::new(p.components.clone()), ..Default::default() },
        expression: Expression::default(),
        sculpt: Sculpt::empty(model.vertex_count()),
        appearance: p.appearance.clone(),
        hair: Groom { groups: p.hair.groups(model)? },
    })
}

pub(crate) fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(Error::Invalid(format!("a name takes 1 to {MAX_NAME} printable characters")));
    }
    Ok(name.to_owned())
}

fn set_weight(e: &mut Expression, name: &str, value: f32) {
    if value == 0.0 {
        e.weights.remove(name);
    } else {
        e.weights.insert(name.to_owned(), value);
    }
}

fn set_parameters(model: &Model, doc: &mut Document, values: &BTreeMap<String, SidedValue>) -> Result<()> {
    for (id, value) in values {
        let info = &model.parameter_info[model.parameter(id)?];
        let [l, r] = match *value {
            SidedValue::Both(v) => [v, v],
            SidedValue::Sides { left, right } if info.sided || left == right => [left, right],
            SidedValue::Sides { .. } => {
                return Err(Error::Invalid(format!("{id} is a midline parameter and takes a single value")));
            }
        };
        check_range(id, l, -1.0, 1.0)?;
        check_range(id, r, -1.0, 1.0)?;
        if l == 0.0 && r == 0.0 {
            doc.identity.parameters.remove(id);
        } else {
            doc.identity.parameters.insert(id.clone(), [l, r]);
        }
    }
    Ok(())
}

fn reset_shape(model: &Model, doc: &mut Document, group: Option<&str>) -> Result<()> {
    let Some(group) = group else {
        doc.identity.parameters.clear();
        doc.identity.handles.clear();
        return Ok(());
    };
    let mut groups: Vec<&str> = model.parameter_info.iter().map(|p| p.group.as_str()).collect();
    groups.extend(model.handles.iter().map(|h| h.info.group.as_str()));
    groups.sort_unstable();
    groups.dedup();
    if !groups.contains(&group) {
        return Err(Error::unknown("group", group, groups));
    }
    for p in model.parameter_info.iter().filter(|p| p.group == group) {
        doc.identity.parameters.remove(&p.id);
    }
    for h in model.handles.iter().filter(|h| h.info.group == group) {
        doc.identity.handles.remove(&h.info.id);
    }
    Ok(())
}

fn blend(model: &Model, doc: &mut Document, weights: &BTreeMap<String, f32>) -> Result<()> {
    let mut total = 0.0;
    let mut out = vec![0.0; model.identity_names.len()];
    for (id, w) in weights {
        check_range(id, *w, 0.0, 1.0)?;
        let p = model.preset(id)?;
        total += w;
        out.iter_mut().zip(&p.components).for_each(|(o, c)| *o += c * w);
    }
    if total <= 0.0 {
        return Err(Error::Invalid("at least one blend weight must be above zero".into()));
    }
    out.iter_mut().for_each(|o| *o /= total);
    doc.identity.components = Arc::new(out);
    Ok(())
}

/// Move handles away from where `start` has them and write the result to `doc`.
pub(crate) fn move_handles(
    model: &Model,
    start: &Document,
    doc: &mut Document,
    moves: &[HandleMove],
    target: RigTarget,
    symmetric: bool,
) -> Result<()> {
    if moves.is_empty() {
        return Err(Error::Invalid("no handle moves given".into()));
    }
    let mut goals: Vec<Goal> = Vec::new();
    for m in moves {
        let d = Vec3::from(m.displacement) * 1e-3;
        if !d.is_finite() || d.length() > 0.1 {
            return Err(Error::Invalid(format!("displacement of {} must be at most 100 mm", m.handle)));
        }
        let handle = model.handle(&m.handle)?;
        let info = &model.handles[handle].info;
        let mirrored = d * Vec3::new(-1.0, 1.0, 1.0);
        if symmetric && info.side != Side::Center {
            goals.push(Goal { handle: model.handle(&info.mirror)?, displacement: mirrored });
        }
        let d = if symmetric && info.side == Side::Center { d * Vec3::new(0.0, 1.0, 1.0) } else { d };
        goals.push(Goal { handle, displacement: d });
    }
    match target {
        RigTarget::Shape => {
            for g in &goals {
                let info = &model.handles[g.handle].info;
                let from = start.identity.handles.get(&info.id).copied().unwrap_or(Vec3::ZERO);
                doc.identity.handles.insert(info.id.clone(), limit(from + g.displacement, info.limit));
            }
        }
        RigTarget::Expression => {
            let mut from = vec![0.0; model.expression_names.len()];
            for (name, w) in &start.expression.weights {
                if let Some(k) = model.expression(name) {
                    from[k] = *w;
                }
            }
            let solved = solver::solve(model, &goals, &from);
            doc.expression.weights = start.expression.weights.clone();
            for (k, w) in solved.into_iter().enumerate() {
                if w != from[k] {
                    set_weight(&mut doc.expression, &model.expression_names[k], w);
                }
            }
        }
    }
    Ok(())
}

fn sculpt_stroke(model: &Model, doc: &mut Document, eval: &Evaluator, s: &Stroke) -> Result<()> {
    s.brush.validate()?;
    if !doc.sculpt.enabled {
        return Err(Error::Invalid("the sculpt layer is hidden; enable it before sculpting".into()));
    }
    let normals = eval.posed_normals(model);
    let surface = Surface { model, rest: &eval.rest, posed: &eval.posed, normals: &normals };
    let seed = s.at.vertex(model, &eval.posed)?;
    let prints = surface.footprints(seed, eval.posed[seed], &s.brush);
    let start = doc.sculpt.delta.clone();
    let delta = Arc::make_mut(&mut doc.sculpt.delta);
    if s.brush.tool == Tool::Grab {
        let d = s.displacement.ok_or_else(|| Error::Invalid("grab needs a displacement".into()))?;
        let d = Vec3::from(d) * 1e-3;
        if !d.is_finite() || d.length() > 0.1 {
            return Err(Error::Invalid("grab displacement must be at most 100 mm".into()));
        }
        sculpt::grab(model, &prints, &start, d * s.brush.strength, delta);
    } else {
        if s.displacement.is_some() {
            return Err(Error::Invalid("only grab takes a displacement".into()));
        }
        let repeat = s.repeat.unwrap_or(10);
        if !(1..=100).contains(&repeat) {
            return Err(Error::Invalid("repeat must be between 1 and 100".into()));
        }
        for _ in 0..repeat {
            sculpt::dab(&surface, &prints, &s.brush, delta);
        }
    }
    Ok(())
}

/// Small deterministic generator; results must not change between versions.
struct Noise(u32);

impl Noise {
    fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) ^ 0xA5A5_1F2D | 1)
    }

    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    fn gaussian(&mut self) -> f32 {
        (0..12).map(|_| self.uniform()).sum::<f32>() - 6.0
    }
}
