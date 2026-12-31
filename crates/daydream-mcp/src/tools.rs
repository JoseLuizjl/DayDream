use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine;
use daydream_core::command::{HandleMove, RigTarget, SidedValue};
use daydream_core::appearance::AppearancePatch;
use daydream_core::export::{self, Options};
use daydream_core::groom::GroupPatch;
use daydream_core::groom::edit::{GroomStroke, Settle};
use daydream_core::groom::strands;
use daydream_core::project::{self, EXTENSION};
use daydream_core::sculpt::Stroke;
use daydream_core::view::ViewPatch;
use daydream_core::{Command, Configuration, Origin, Session, scene};
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::files::{list_projects, resolve};
use crate::host::{CaptureRequest, Host, MAX_CAPTURE};

const INSTRUCTIONS: &str = "Edits the realistic 3D character open in DayDream. The person at the desktop sees every change live \
and shares the undo history. Work in small steps: get_character and list_options first, then edit, then capture_viewport to look at \
the result and refine. Lengths are millimeters and angles degrees. +x is the character's left, +y up, +z forward, out of the face. \
Shape edits change the identity, expressions pose it, and sculpting is a third layer on top; none of them overwrites another. \
Hair is a list of groups (scalp, brows, lashes, beard, fur and so on), each with its own shape, material and physics; tools take a \
group id, an area or \"all\". \
Group related edits with edit_character so that they undo together.";

#[derive(Clone)]
pub struct Tools {
    host: Arc<dyn Host>,
    tool_router: ToolRouter<Self>,
}

type Reply = Result<CallToolResult, rmcp::ErrorData>;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Section {
    Presets,
    Parameters,
    Handles,
    Expressions,
    Appearance,
    Hair,
    Regions,
    All,
}

#[derive(Deserialize, JsonSchema)]
struct ListOptions {
    section: Section,
}

#[derive(Deserialize, JsonSchema)]
struct Create {
    /// Preset id from list_options.
    preset: String,
    configuration: Option<Configuration>,
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Geometry {
    configuration: Configuration,
}

#[derive(Deserialize, JsonSchema)]
struct Shape {
    /// Parameter ids with values from -1 to 1. Use {"left": a, "right": b} on
    /// sided parameters for natural asymmetry.
    #[serde(default)]
    values: BTreeMap<String, SidedValue>,
    /// Reset this group first, or "all".
    reset: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Faces {
    /// Preset ids with weights from 0 to 1. The mix replaces the base face.
    presets: Option<BTreeMap<String, f32>>,
    /// Vary the base face with this seed.
    seed: Option<u32>,
    /// Strength of the variation, 0 to 1. Defaults to 0.4.
    amount: Option<f32>,
}

#[derive(Deserialize, JsonSchema)]
struct Handles {
    moves: Vec<HandleMove>,
    /// "shape" changes the identity; "expression" finds the expression that
    /// brings the handles there.
    #[serde(default)]
    target: RigTarget,
    /// Mirror each move across the face.
    #[serde(default)]
    symmetric: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Strokes {
    strokes: Vec<Stroke>,
}

#[derive(Deserialize, JsonSchema)]
struct SculptLayer {
    enabled: Option<bool>,
    /// Blend of the sculpt over the shape, 0 to 1.
    strength: Option<f32>,
    /// Remove sculpting from this region, or from "all".
    clear: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Gaze {
    yaw: f32,
    pitch: f32,
}

#[derive(Deserialize, JsonSchema)]
struct Express {
    /// Return to neutral before applying the rest.
    #[serde(default)]
    reset: bool,
    preset: Option<String>,
    /// Preset strength, 0 to 1. Defaults to 1.
    intensity: Option<f32>,
    /// Expression weights from 0 to 1, applied over the preset. A name without
    /// `_l` or `_r` sets both sides.
    #[serde(default)]
    weights: BTreeMap<String, f32>,
    gaze: Option<Gaze>,
}

#[derive(Deserialize, JsonSchema)]
struct Hairstyle {
    /// Style id from list_options with section "hair".
    style: String,
    /// Keep the hair already there. By default a style replaces the hair of
    /// the areas it covers.
    #[serde(default)]
    add: bool,
}

#[derive(Deserialize, JsonSchema)]
struct HairSettings {
    /// Group id, area, or "all".
    group: String,
    #[serde(flatten)]
    changes: GroupPatch,
}

#[derive(Deserialize, JsonSchema)]
struct GroomStrokes {
    /// Group id, area, or "all".
    group: String,
    strokes: Vec<GroomStroke>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SettleHair {
    /// Group id, area, or "all".
    group: String,
    /// Simulated time, 0.1 to 8 seconds. Defaults to 2.
    seconds: Option<f32>,
    /// Head orientation meanwhile as pitch, yaw and roll in degrees. Positive
    /// pitch looks down.
    lean: Option<[f32; 3]>,
    /// Wind speed in meters per second.
    wind: Option<f32>,
    /// 0 blows towards the face, 90 from the character's left.
    wind_direction: Option<f32>,
}

#[derive(Deserialize, JsonSchema)]
struct HairGroup {
    /// Group id, area, or "all".
    group: String,
}

#[derive(Deserialize, JsonSchema)]
struct Edits {
    /// Name of the undo step.
    label: String,
    /// Applied in order, all or nothing.
    edits: Vec<Command>,
}

#[derive(Deserialize, JsonSchema)]
struct Group {
    label: String,
}

#[derive(Deserialize, JsonSchema)]
struct EndGroup {
    /// False restores the state from before the group.
    keep: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Steps {
    /// Defaults to 1.
    steps: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct Capture {
    /// Pixels, 64 to 2048. Defaults to 768 by 768.
    width: Option<u32>,
    height: Option<u32>,
    /// Draw the rig handles over the image.
    #[serde(default)]
    show_rig: bool,
    /// Film quality: every hair, soft shadows and no aliasing. Takes several
    /// seconds, so use it for final images.
    #[serde(default)]
    film: bool,
    /// Camera and lighting to set before capturing.
    view: Option<ViewPatch>,
}

#[derive(Deserialize, JsonSchema)]
struct FileName {
    /// Name without folder or extension.
    name: String,
    /// Allow replacing an existing file.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
struct OpenFile {
    name: String,
    /// Open even if the current character has unsaved changes.
    #[serde(default)]
    discard_changes: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Export {
    /// Name without folder or extension.
    name: String,
    #[serde(default)]
    overwrite: bool,
    /// Include expressions as morph targets. Defaults to true.
    morph_targets: Option<bool>,
    /// Include hair, brows and lashes as ribbons. Defaults to true.
    hair: Option<bool>,
    /// 512, 1024, 2048 or 4096. Defaults to 2048.
    texture_size: Option<u32>,
}

fn refuse(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message)])
}

/// Positions in millimeters keep replies short and easy to reason about.
fn mm(v: [f32; 3]) -> [f32; 3] {
    v.map(|c| (c * 10_000.0).round() / 10.0)
}

fn summary(s: &Session) -> Value {
    json!({ "name": s.document().name, "status": s.status() })
}

fn character(s: &Session) -> Value {
    let d = s.document();
    let handles: Map<String, Value> = d.identity.handles.iter().map(|(k, v)| (k.clone(), json!(mm(v.to_array())))).collect();
    let sculpted = d.sculpt.delta.iter().filter(|v| v.length() > 1e-5).count();
    let deepest = d.sculpt.delta.iter().map(|v| v.length()).fold(0.0, f32::max) * 1000.0;
    json!({
        "name": d.name,
        "configuration": d.configuration,
        "shape": { "preset": d.identity.preset, "parameters": d.identity.parameters, "handle_offsets_mm": handles },
        "expression": d.expression,
        "sculpt": { "enabled": d.sculpt.enabled, "strength": d.sculpt.strength, "vertices": sculpted, "deepest_mm": deepest },
        "appearance": d.appearance,
        "hair": hair(s),
        "view": s.view(),
        "measurements_mm": measurements(s),
        "status": s.status(),
        "history": s.history().iter().rev().take(10).map(|e| json!([e.label, e.origin])).collect::<Vec<_>>(),
    })
}

/// Hair groups with their settings and the length of their guides.
fn hair(s: &Session) -> Vec<Value> {
    let describe = |g: &daydream_core::groom::Group| {
        let mut v = json!(g);
        let guides = strands::shaped(g);
        let long = (0..guides.count()).map(|k| strands::length(guides.guide(k)));
        let (total, longest) = long.fold((0.0, 0.0f32), |(sum, top), l| (sum + l, top.max(l)));
        v["guides"] = json!({
            "count": guides.count(),
            "mean_length_mm": (total / guides.count().max(1) as f32 * 1e3).round(),
            "longest_mm": (longest * 1e3).round(),
        });
        v
    };
    s.document().hair.groups.iter().map(describe).collect()
}

/// Distances between landmarks of the current pose.
fn measurements(s: &Session) -> Value {
    let model = s.model();
    let at = |id: &str| model.handle(id).ok().map(|h| s.evaluated().posed[model.handles[h].vertex]);
    let mut out = Map::new();
    for (name, a, b) in [
        ("face_height", "forehead", "chin"),
        ("cheekbone_width", "cheekbone_l", "cheekbone_r"),
        ("jaw_width", "jaw_angle_l", "jaw_angle_r"),
        ("eye_width_left", "eye_inner_l", "eye_outer_l"),
        ("eye_width_right", "eye_inner_r", "eye_outer_r"),
        ("eye_opening_left", "lid_upper_l", "lid_lower_l"),
        ("eye_opening_right", "lid_upper_r", "lid_lower_r"),
        ("between_eyes", "eye_inner_l", "eye_inner_r"),
        ("nose_width", "nose_ala_l", "nose_ala_r"),
        ("nose_length", "nose_bridge", "nose_base"),
        ("mouth_width", "mouth_corner_l", "mouth_corner_r"),
        ("nose_to_chin", "nose_base", "chin"),
    ] {
        if let (Some(a), Some(b)) = (at(a), at(b)) {
            out.insert(name.into(), json!((a.distance(b) * 10_000.0).round() / 10.0));
        }
    }
    out.into()
}

impl Tools {
    fn edit(&self, commands: &[Command], label: Option<&str>) -> Reply {
        let mut s = self.host.lock();
        let result = match (label, commands) {
            (_, []) => return Ok(refuse("nothing to change")),
            (None, [only]) => s.execute(only, Origin::Agent),
            (label, many) => {
                let first = many[0].label();
                s.execute_all(many, label.unwrap_or(&first), Origin::Agent)
            }
        };
        self.reply(s, result.map(|()| None))
    }

    /// Release the session, tell the interface and describe the outcome.
    fn reply(&self, s: std::sync::MutexGuard<'_, Session>, result: daydream_core::Result<Option<Value>>) -> Reply {
        let outcome = match result {
            Ok(extra) => {
                let mut v = summary(&s);
                if let (Some(Value::Object(extra)), Value::Object(v)) = (extra, &mut v) {
                    v.extend(extra);
                }
                CallToolResult::structured(v)
            }
            Err(e) => refuse(e.to_string()),
        };
        drop(s);
        self.host.changed();
        Ok(outcome)
    }
}

#[tool_router(router = tool_router)]
impl Tools {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self { host, tool_router: Self::tool_router() }
    }

    #[tool(
        description = "Describe the open character: shape, expression, sculpt, appearance, hair groups, camera, face measurements in millimeters, and recent history.",
        annotations(read_only_hint = true)
    )]
    async fn get_character(&self) -> Reply {
        Ok(CallToolResult::structured(character(&self.host.lock())))
    }

    #[tool(
        description = "List valid names and ranges: presets, shape parameters, rig handles with their current positions in millimeters, expressions, appearance settings, hairstyles with every hair setting as [minimum, maximum, default], and sculpt regions.",
        annotations(read_only_hint = true)
    )]
    async fn list_options(&self, Parameters(p): Parameters<ListOptions>) -> Reply {
        let s = self.host.lock();
        let mut all = scene::catalog(s.model());
        let handles: Vec<Value> = s
            .model()
            .handles
            .iter()
            .map(|h| json!({ "id": h.info.id, "group": h.info.group, "limit_mm": h.info.limit * 1000.0, "position_mm": mm(s.evaluated().posed[h.vertex].to_array()) }))
            .collect();
        let mut take = |k: &str| all.get_mut(k).map(Value::take).unwrap_or_default();
        let out = match p.section {
            Section::Presets => json!({ "presets": take("presets") }),
            Section::Parameters => json!({ "range": [-1, 1], "parameters": take("parameters") }),
            Section::Handles => json!({ "handles": handles }),
            Section::Expressions => json!({ "presets": take("expressionPresets"), "expressions": take("expressions"), "gaze_limits": take("gazeLimits") }),
            Section::Appearance => take("appearance"),
            Section::Hair => take("hair"),
            Section::Regions => json!({ "regions": take("regions") }),
            Section::All => {
                all["handles"] = handles.into();
                all
            }
        };
        Ok(CallToolResult::structured(out))
    }

    #[tool(description = "Replace the character with a preset face. Undo brings the previous character back.")]
    async fn create_character(&self, Parameters(p): Parameters<Create>) -> Reply {
        self.edit(&[Command::NewCharacter { preset: p.preset, configuration: p.configuration, name: p.name }], None)
    }

    #[tool(description = "Show the head alone, with the neck, or with neck and shoulders. Customizations are kept.")]
    async fn set_geometry(&self, Parameters(p): Parameters<Geometry>) -> Reply {
        self.edit(&[Command::SetConfiguration { configuration: p.configuration }], None)
    }

    #[tool(description = "Set shape parameters such as nose_width or jaw_angle_height. Values are absolute, not relative.")]
    async fn set_shape(&self, Parameters(p): Parameters<Shape>) -> Reply {
        let mut c = Vec::new();
        if let Some(group) = p.reset {
            c.push(Command::ResetShape { group: (group != "all").then_some(group) });
        }
        if !p.values.is_empty() {
            c.push(Command::SetParameters { values: p.values });
        }
        self.edit(&c, None)
    }

    #[tool(description = "Change the base face: blend presets, vary it with a seed, or both. Parameters, sculpt and expression are kept.")]
    async fn change_face(&self, Parameters(p): Parameters<Faces>) -> Reply {
        let mut c = Vec::new();
        if let Some(weights) = p.presets {
            c.push(Command::BlendPresets { weights });
        }
        if let Some(seed) = p.seed {
            c.push(Command::Randomize { seed, amount: p.amount.unwrap_or(0.4) });
        }
        self.edit(&c, None)
    }

    #[tool(description = "Drag rig handles by a displacement in millimeters, to reshape the face or to pose an expression.")]
    async fn move_rig_handles(&self, Parameters(p): Parameters<Handles>) -> Reply {
        self.edit(&[Command::MoveHandles { moves: p.moves, target: p.target, symmetric: p.symmetric }], None)
    }

    #[tool(
        description = "Sculpt the surface with grab, pinch, inflate, smooth or restore strokes at a rig handle or a point in millimeters. Displacements are limited per region to stay anatomical."
    )]
    async fn sculpt(&self, Parameters(p): Parameters<Strokes>) -> Reply {
        self.edit(&[Command::Sculpt { strokes: p.strokes }], None)
    }

    #[tool(description = "Show, hide, fade or clear the sculpt layer.")]
    async fn set_sculpt_layer(&self, Parameters(p): Parameters<SculptLayer>) -> Reply {
        let mut c = Vec::new();
        if let Some(region) = p.clear {
            c.push(Command::ClearSculpt { region: (region != "all").then_some(region) });
        }
        if p.enabled.is_some() || p.strength.is_some() {
            c.push(Command::SetSculptLayer { enabled: p.enabled, strength: p.strength });
        }
        self.edit(&c, None)
    }

    #[tool(description = "Pose the face with a preset, individual expression weights and gaze. The identity does not change.")]
    async fn set_expression(&self, Parameters(p): Parameters<Express>) -> Reply {
        let mut c = Vec::new();
        if p.reset {
            c.push(Command::ResetExpression);
        }
        if let Some(preset) = p.preset {
            c.push(Command::ApplyExpressionPreset { preset, intensity: p.intensity.unwrap_or(1.0) });
        }
        if !p.weights.is_empty() {
            c.push(Command::SetExpression { weights: p.weights, replace: false });
        }
        if let Some(g) = p.gaze {
            c.push(Command::SetGaze { yaw: g.yaw, pitch: g.pitch });
        }
        self.edit(&c, None)
    }

    #[tool(description = "Change skin and eyes. Omitted settings keep their value.")]
    async fn set_appearance(&self, Parameters(changes): Parameters<AppearancePatch>) -> Reply {
        self.edit(&[Command::SetAppearance { changes }], None)
    }

    #[tool(
        description = "Give the character a hairstyle, brows, lashes, a beard, body hair or fur. It replaces the hair of the same area and takes over its color."
    )]
    async fn set_hairstyle(&self, Parameters(p): Parameters<Hairstyle>) -> Reply {
        let style = p.style;
        self.edit(&[if p.add { Command::AddHair { style } } else { Command::SetHairstyle { style } }], None)
    }

    #[tool(
        description = "Change the shape (density, length, curl, clumping, frizz...), material (pigment, dye, roughness, wetness...) or physics of hair groups. Omitted settings keep their value."
    )]
    async fn set_hair(&self, Parameters(p): Parameters<HairSettings>) -> Reply {
        if p.changes == GroupPatch::default() {
            return Ok(refuse("nothing to change; put settings under shape, material or physics"));
        }
        self.edit(&[Command::SetHair { group: p.group, changes: Box::new(p.changes) }], None)
    }

    #[tool(
        description = "Groom hair with comb, grow, cut, lift, smooth, part, clump, curl, frizz or density strokes at a rig handle or a point in millimeters. The point can lie away from the skin to reach the lengths."
    )]
    async fn groom_hair(&self, Parameters(p): Parameters<GroomStrokes>) -> Reply {
        self.edit(&[Command::GroomHair { group: p.group, strokes: p.strokes }], None)
    }

    #[tool(
        description = "Let hair fall under gravity and wind for a while, with the head leaned if wanted, and keep the result as its groomed shape."
    )]
    async fn settle_hair(&self, Parameters(p): Parameters<SettleHair>) -> Reply {
        let usual = Settle::default();
        let settle = Settle {
            seconds: p.seconds.unwrap_or(usual.seconds),
            lean: p.lean.unwrap_or(usual.lean),
            wind: p.wind.unwrap_or(usual.wind),
            wind_direction: p.wind_direction.unwrap_or(usual.wind_direction),
        };
        self.edit(&[Command::SettleHair { group: p.group, settle }], None)
    }

    #[tool(description = "Undo all grooming of hair groups: their guides return to the preset, their settings stay.")]
    async fn reset_hair(&self, Parameters(p): Parameters<HairGroup>) -> Reply {
        self.edit(&[Command::ResetHair { group: p.group }], None)
    }

    #[tool(description = "Remove hair groups from the character.")]
    async fn remove_hair(&self, Parameters(p): Parameters<HairGroup>) -> Reply {
        self.edit(&[Command::RemoveHair { group: p.group }], None)
    }

    #[tool(description = "Apply several edits of any kind as one undo step. If one fails, none is applied.")]
    async fn edit_character(&self, Parameters(p): Parameters<Edits>) -> Reply {
        if p.edits.len() > 100 {
            return Ok(refuse("at most 100 edits fit in one step"));
        }
        let label: String = p.label.chars().filter(|c| !c.is_control()).take(60).collect();
        self.edit(&p.edits, Some(&label))
    }

    #[tool(description = "Collect the following edits into one undo step until end_group. The person cannot edit meanwhile, so keep groups short.")]
    async fn begin_group(&self, Parameters(p): Parameters<Group>) -> Reply {
        let mut s = self.host.lock();
        let label: String = p.label.chars().filter(|c| !c.is_control()).take(60).collect();
        let result = s.begin(&label, Origin::Agent);
        self.reply(s, result.map(|()| None))
    }

    #[tool(description = "Close the group opened by begin_group, keeping or discarding its edits.")]
    async fn end_group(&self, Parameters(p): Parameters<EndGroup>) -> Reply {
        let mut s = self.host.lock();
        let result = if p.keep { s.commit(Origin::Agent) } else { s.cancel(Origin::Agent) };
        self.reply(s, result.map(|()| None))
    }

    #[tool(description = "Undo the latest edits, including those made in the desktop interface.")]
    async fn undo(&self, Parameters(p): Parameters<Steps>) -> Reply {
        self.step(p.steps, "undone", Session::undo)
    }

    #[tool(description = "Redo edits that were undone.")]
    async fn redo(&self, Parameters(p): Parameters<Steps>) -> Reply {
        self.step(p.steps, "redone", Session::redo)
    }

    #[tool(
        description = "Set the camera, lighting, shading and hair motion preview that the person sees and captures use. Not part of the undo history."
    )]
    async fn set_view(&self, Parameters(patch): Parameters<ViewPatch>) -> Reply {
        let mut s = self.host.lock();
        let result = s.set_view(&patch);
        let view = json!({ "view": s.view() });
        self.reply(s, result.map(|()| Some(view)))
    }

    #[tool(description = "Render the character and return a PNG. Look at it after editing and refine what does not match the goal.")]
    async fn capture_viewport(&self, Parameters(p): Parameters<Capture>) -> Reply {
        let (width, height) = (p.width.unwrap_or(768), p.height.unwrap_or(768));
        if !(64..=MAX_CAPTURE).contains(&width) || !(64..=MAX_CAPTURE).contains(&height) {
            return Ok(refuse(format!("width and height must be between 64 and {MAX_CAPTURE}")));
        }
        if let Some(patch) = p.view {
            let result = self.host.lock().set_view(&patch);
            if let Err(e) = result {
                return Ok(refuse(e.to_string()));
            }
            self.host.changed();
        }
        match self.host.capture(CaptureRequest { width, height, rig: p.show_rig, film: p.film }).await {
            Ok(png) => {
                let data = base64::engine::general_purpose::STANDARD.encode(png);
                let note = json!({ "width": width, "height": height, "view": self.host.lock().view() });
                Ok(CallToolResult::success(vec![ContentBlock::image(data, "image/png"), ContentBlock::text(note.to_string())]))
            }
            Err(e) => Ok(refuse(e)),
        }
    }

    #[tool(description = "List the saved projects.", annotations(read_only_hint = true))]
    async fn list_projects(&self) -> Reply {
        let open = self.host.project_path().and_then(|p| Some(p.file_stem()?.to_str()?.to_owned()));
        Ok(CallToolResult::structured(json!({ "projects": list_projects(&self.host.projects()), "open": open })))
    }

    #[tool(description = "Save the character as an editable project in the projects folder.")]
    async fn save_project(&self, Parameters(p): Parameters<FileName>) -> Reply {
        let path = match resolve(&self.host.projects(), &p.name, EXTENSION) {
            Ok(path) => path,
            Err(e) => return Ok(refuse(e)),
        };
        if path.exists() && !p.overwrite && self.host.project_path().as_ref() != Some(&path) {
            return Ok(refuse(format!("\"{}\" already exists; set overwrite to replace it", p.name)));
        }
        let thumbnail = self.host.capture(CaptureRequest { width: 256, height: 256, rig: false, film: false }).await.ok();
        let mut s = self.host.lock();
        let revision = s.revision();
        let saved = project::encode(s.model(), s.document(), s.view(), thumbnail.as_deref())
            .and_then(|bytes| std::fs::create_dir_all(self.host.projects()).map_err(Into::into).map(|()| bytes))
            .and_then(|bytes| project::write_atomic(&path, &bytes));
        if saved.is_ok() {
            s.mark_saved(revision);
            self.host.set_project_path(path);
        }
        self.reply(s, saved.map(|()| Some(json!({ "saved": p.name }))))
    }

    #[tool(description = "Open a project from the projects folder.", annotations(destructive_hint = true))]
    async fn open_project(&self, Parameters(p): Parameters<OpenFile>) -> Reply {
        let path = match resolve(&self.host.projects(), &p.name, EXTENSION) {
            Ok(path) => path,
            Err(e) => return Ok(refuse(e)),
        };
        let mut s = self.host.lock();
        if s.status().dirty && !p.discard_changes {
            return Ok(refuse("the open character has unsaved changes; save it or set discard_changes"));
        }
        let opened = std::fs::read(&path)
            .map_err(Into::into)
            .and_then(|bytes| project::decode(s.model(), &bytes))
            .and_then(|(doc, view)| s.open(doc, view));
        if opened.is_ok() {
            self.host.set_project_path(path);
        }
        self.reply(s, opened.map(|()| None))
    }

    #[tool(description = "Export a binary glTF file with baked materials to the exports folder inside the projects folder.")]
    async fn export_glb(&self, Parameters(p): Parameters<Export>) -> Reply {
        let folder = self.host.projects().join("exports");
        let path = match resolve(&folder, &p.name, "glb") {
            Ok(path) => path,
            Err(e) => return Ok(refuse(e)),
        };
        if path.exists() && !p.overwrite {
            return Ok(refuse(format!("\"{}\" already exists; set overwrite to replace it", p.name)));
        }
        // Baking takes a while; work on a copy so editing can continue.
        let (model, doc) = {
            let s = self.host.lock();
            (s.model().clone(), s.document().clone())
        };
        let options = Options {
            morphs: p.morph_targets.unwrap_or(true),
            hair: p.hair.unwrap_or(true),
            texture_size: p.texture_size.unwrap_or(2048),
        };
        let written = tokio::task::spawn_blocking(move || {
            let glb = export::glb(&model, &doc, options)?;
            std::fs::create_dir_all(&folder)?;
            project::write_atomic(&path, &glb).map(|()| glb.len())
        });
        Ok(match written.await {
            Ok(Ok(bytes)) => CallToolResult::structured(json!({ "exported": format!("exports/{}.glb", p.name), "bytes": bytes })),
            Ok(Err(e)) => refuse(e.to_string()),
            Err(_) => refuse("the export stopped unexpectedly"),
        })
    }
}

impl Tools {
    fn step(&self, steps: Option<u32>, name: &str, f: fn(&mut Session) -> daydream_core::Result<Option<String>>) -> Reply {
        let mut s = self.host.lock();
        let mut labels = Vec::new();
        let mut failure = None;
        for _ in 0..steps.unwrap_or(1).clamp(1, 200) {
            match f(&mut s) {
                Ok(Some(label)) => labels.push(label),
                Ok(None) => break,
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        let result = match failure {
            Some(e) => Err(e),
            None => Ok(Some(json!({ name: labels }))),
        };
        self.reply(s, result)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("daydream", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
