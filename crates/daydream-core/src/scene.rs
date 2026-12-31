//! Binary payloads for the viewport.
//!
//! A bundle is `[json length u32][json][padding][arrays]`. The JSON maps each
//! array name to its element type, offset and length, so the interface can
//! create typed views without copying.

use glam::Vec3;
use half::f16;
use rayon::prelude::*;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::appearance::{Appearance, eye_colors};
use crate::document::Document;
use crate::evaluate::vertex_normals;
use crate::expression::{GAZE_PITCH, GAZE_YAW, PRESETS, is_gaze_shape};
use crate::groom::brush::RADIUS_MM as GROOM_RADIUS_MM;
use crate::groom::edit::MAX_WIND;
use crate::groom::{Area, Group, Material, Physics, Shape, strands, styles::STYLES};
use crate::model::{Model, PART_CORNEA, PART_EYE, PART_TEETH_LOWER, PART_TEETH_UPPER, PART_TONGUE};
use crate::sculpt::RADIUS_MM;
use crate::session::{Session, Status};
use crate::view::View;

#[derive(Default)]
pub(crate) struct Bundle {
    arrays: Map<String, Value>,
    body: Vec<u8>,
}

impl Bundle {
    pub(crate) fn put<const N: usize>(&mut self, name: &str, kind: &str, items: impl Iterator<Item = [u8; N]>) {
        self.body.resize(self.body.len().next_multiple_of(4), 0);
        let offset = self.body.len();
        items.for_each(|b| self.body.extend(b));
        self.arrays.insert(name.to_owned(), json!([kind, offset, (self.body.len() - offset) / N]));
    }

    fn triangles(&mut self, name: &str, list: &[[u16; 3]]) {
        self.put(name, "u16", list.iter().flatten().map(|v| v.to_le_bytes()));
    }

    pub(crate) fn finish(self, meta: Value) -> Vec<u8> {
        let mut head = json!({ "meta": meta, "arrays": self.arrays }).to_string().into_bytes();
        head.resize(head.len().next_multiple_of(4), b' ');
        let mut out = Vec::with_capacity(4 + head.len() + self.body.len());
        out.extend((head.len() as u32).to_le_bytes());
        out.extend(head);
        out.extend(self.body);
        out
    }
}

/// Texels per row of the morph textures.
const MORPH_WIDTH: usize = 160;

/// Everything about the head model that never changes.
pub fn model_bundle(model: &Model) -> Vec<u8> {
    let mut b = Bundle::default();
    let r = &model.render;
    let count = r.a.len();
    b.put("a", "u16", r.a.iter().map(|v| v.to_le_bytes()));
    b.put("b", "u16", r.b.iter().map(|v| v.to_le_bytes()));
    b.put("t", "f32", r.t.iter().map(|v| v.to_le_bytes()));
    b.put("uv", "f32", r.uv.iter().flatten().map(|v| v.to_le_bytes()));
    b.put("template", "f32", model.positions.iter().flat_map(|p| p.to_array()).map(f32::to_le_bytes));
    for (c, name) in model.configurations.iter().zip(["head", "head_neck", "head_shoulders"]) {
        b.triangles(&format!("{name}.skin"), &c.skin);
        b.triangles(&format!("{name}.bust"), &c.bust);
        b.triangles(&format!("{name}.cap"), &c.cap);
    }
    for (name, k) in [
        ("eye_l", PART_EYE[0]),
        ("eye_r", PART_EYE[1]),
        ("cornea_l", PART_CORNEA[0]),
        ("cornea_r", PART_CORNEA[1]),
        ("teeth_upper", PART_TEETH_UPPER),
        ("teeth_lower", PART_TEETH_LOWER),
        ("tongue", PART_TONGUE),
    ] {
        b.triangles(name, &model.part_index[k as usize]);
    }
    b.put("diagonals", "u16", model.diagonals.iter().flatten().map(|v| v.to_le_bytes()));

    // Per model vertex: lid guard (negative for the right eye), scalp density,
    // thin tissue, and the tooth tint.
    let mut guard = vec![0.0f32; model.vertex_count()];
    for g in &model.lids {
        guard[g.vertex] = if g.eye == 0 { g.ratio } else { -g.ratio };
    }
    b.put("guard", "f32", guard.iter().map(|v| v.to_le_bytes()));
    let ears = model.region("ears").unwrap_or(u8::MAX);
    let mouth = [model.region("upper_lip_region"), model.region("lower_lip_region"), model.region("mouth_sock")];
    let mouth = mouth.map(|r| r.unwrap_or(u8::MAX));
    b.put(
        "mask",
        "u8",
        (0..model.vertex_count()).flat_map(|v| {
            let region = model.region[v];
            let flag = |on: bool| if on { 255 } else { 0 };
            [model.scalp[v], flag(region == ears), flag(mouth.contains(&region)), model.mouth_tint[v][0]].map(|c| [c])
        }),
    );
    b.put("depth", "u8", model.mouth_tint.iter().map(|t| [t[1]]));

    let shapes = model.expression_names.len();
    let rows = count.div_ceil(MORPH_WIDTH);
    let mut rest = Vec::new();
    vertex_normals(&model.positions, &model.triangles, &mut rest);
    let layers: Vec<(Vec<[u8; 2]>, Vec<[u8; 2]>)> = (0..shapes)
        .into_par_iter()
        .map(|k| {
            let mut moved = model.positions.clone();
            model.expressions.shape(k).for_each(|(v, d)| moved[v] += d);
            let mut n = Vec::new();
            vertex_normals(&moved, &model.triangles, &mut n);
            let layer = |f: &dyn Fn(usize) -> Vec3| {
                let mut out = Vec::with_capacity(rows * MORPH_WIDTH * 4);
                for i in 0..rows * MORPH_WIDTH {
                    let d = if i < count { f(r.a[i] as usize).lerp(f(r.b[i] as usize), r.t[i]) } else { Vec3::ZERO };
                    out.extend([d.x, d.y, d.z, 0.0].map(|c| f16::from_f32(c).to_le_bytes()));
                }
                out
            };
            // Millimeters keep small deltas well inside the half float range.
            (layer(&|v| (moved[v] - model.positions[v]) * 1e3), layer(&|v| n[v] - rest[v]))
        })
        .collect();
    b.put("morph.position", "u16", layers.iter().flat_map(|l| l.0.iter().copied()));
    b.put("morph.normal", "u16", layers.iter().flat_map(|l| l.1.iter().copied()));

    b.finish(json!({
        "vertices": model.vertex_count(),
        "renderVertices": count,
        "shapes": model.expression_names,
        "morphWidth": MORPH_WIDTH,
        "morphRows": rows,
        "handles": model.handles.iter().map(|h| json!({ "id": h.info.id, "vertex": h.vertex })).collect::<Vec<_>>(),
    }))
}

/// Render strands of one group in the space of the template head.
pub fn hair_bundle(model: &Model, group: &Group, draft: bool) -> Vec<u8> {
    let s = if draft { strands::draft(model, group) } else { strands::build(model, group) };
    let mut b = Bundle::default();
    let floats = |p: &[Vec3]| p.iter().flat_map(|p| p.to_array()).map(f32::to_le_bytes).collect::<Vec<_>>();
    b.put("points", "f32", floats(&s.points).into_iter());
    b.put("light", "u8", s.light.iter().flatten().map(|c| [*c]));
    b.put("shade", "u8", s.shade.iter().flatten().map(|c| [*c]));
    b.put("tint", "u8", s.tint.iter().flatten().map(|c| [*c]));
    b.put("width", "f32", s.width.iter().map(|w| w.to_le_bytes()));
    b.put("guide", "u16", s.guide.iter().flatten().map(|g| g.to_le_bytes()));
    b.put("blend", "f32", s.blend.iter().map(|w| w.to_le_bytes()));
    b.put("reach", "f32", s.reach.iter().map(|w| w.to_le_bytes()));
    b.put("root", "u16", s.root.iter().flatten().map(|v| v.to_le_bytes()));
    b.put("bary", "f32", s.bary.iter().flatten().map(|v| v.to_le_bytes()));
    b.put("guides", "f32", floats(&s.guides.points).into_iter());
    b.finish(json!({
        "id": group.id,
        "key": group.strand_key(),
        "draft": draft,
        "attach": group.attach,
        "strands": s.count(),
        "points": s.per,
        "guides": s.guides.count(),
        "guidePoints": s.guides.per,
    }))
}

/// Names, labels and ranges a client needs to build its controls.
pub fn catalog(model: &Model) -> Value {
    json!({
        "presets": model.presets.iter().map(|p| json!({ "id": p.id, "label": p.label })).collect::<Vec<_>>(),
        "parameters": model.parameter_info,
        "handles": model.handles.iter().map(|h| &h.info).collect::<Vec<_>>(),
        "expressions": model.expression_names.iter().filter(|n| !is_gaze_shape(n)).collect::<Vec<_>>(),
        "expressionPresets": PRESETS.iter().map(|p| json!({ "id": p.id, "label": p.label })).collect::<Vec<_>>(),
        "regions": model.regions.iter().map(|r| r.trim_end_matches("_region")).collect::<Vec<_>>(),
        "gazeLimits": { "yaw": GAZE_YAW, "pitch": GAZE_PITCH },
        "brushRadius": { "min": RADIUS_MM.0, "max": RADIUS_MM.1 },
        "appearance": {
            "ranges": Appearance::ranges().iter().map(|(n, lo, hi)| (n.to_string(), json!([lo, hi]))).collect::<Map<_, _>>(),
            "eyeColors": eye_colors(),
        },
        "hair": {
            "styles": STYLES.iter().map(|s| json!({ "id": s.id, "label": s.label, "area": s.area })).collect::<Vec<_>>(),
            "areas": Area::ALL,
            "shape": settings(Shape::RANGES),
            "material": settings(Material::RANGES),
            "physics": settings(Physics::RANGES),
            "brushRadius": { "min": GROOM_RADIUS_MM.0, "max": GROOM_RADIUS_MM.1 },
            "maxWind": MAX_WIND,
        },
    })
}

/// What the viewport derives from a hair group.
#[derive(Serialize)]
struct HairLook {
    /// Changes when the strands have to be fetched again.
    key: String,
    absorption: [f32; 3],
    color: [f32; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot<'a> {
    status: Status,
    document: &'a Document,
    view: &'a View,
    /// Weights of all blendshapes, including those the gaze drives.
    weights: &'a [f32],
    /// Linear RGB colors derived from the appearance.
    iris: [[f32; 3]; 2],
    /// In the order of the hair groups.
    hair: Vec<HairLook>,
    history: Vec<Value>,
}

fn hair_look(g: &Group) -> HairLook {
    HairLook { key: g.strand_key(), absorption: g.material.absorption(), color: g.material.color() }
}

fn settings(ranges: &[(&str, f32, f32, f32)]) -> Map<String, Value> {
    ranges.iter().map(|(n, lo, hi, at)| ((*n).to_owned(), json!([lo, hi, at]))).collect()
}

/// The state and the geometry that changed since the last call:
/// `[json length u32][json][padding][geometry]`.
pub fn sync_packet(session: &mut Session, full: bool) -> Vec<u8> {
    let look = &session.document().appearance;
    let (outer, inner) = look.iris_color();
    let recent = session.history().iter().rev().take(60);
    let snapshot = Snapshot {
        status: session.status(),
        document: session.document(),
        view: session.view(),
        weights: &session.evaluated().weights,
        iris: [outer, inner],
        hair: session.document().hair.groups.iter().map(hair_look).collect(),
        history: recent.map(|e| json!({ "label": e.label, "origin": e.origin })).collect(),
    };
    let mut head = serde_json::to_vec(&snapshot).expect("snapshots always serialize");
    head.resize(head.len().next_multiple_of(4), b' ');
    let geometry = session.geometry(full);
    let mut out = Vec::with_capacity(4 + head.len() + geometry.len());
    out.extend((head.len() as u32).to_le_bytes());
    out.extend(head);
    out.extend(geometry);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::EYE_COLORS;

    #[test]
    fn eye_colors_are_listed_once() {
        let names = eye_colors();
        assert_eq!(names.len(), EYE_COLORS.len());
        assert!(names.iter().all(|n| names.iter().filter(|m| *m == n).count() == 1));
    }

    #[test]
    fn bundles_index_their_arrays() {
        let mut b = Bundle::default();
        b.put("odd", "u8", [[7u8], [8], [9]].into_iter());
        b.put("wide", "f32", [1.5f32].iter().map(|v| v.to_le_bytes()));
        let out = b.finish(json!({}));
        let len = u32::from_le_bytes(out[..4].try_into().unwrap()) as usize;
        let head: Value = serde_json::from_slice(&out[4..4 + len]).unwrap();
        assert_eq!(head["arrays"]["odd"], json!(["u8", 0, 3]));
        assert_eq!(head["arrays"]["wide"], json!(["f32", 4, 1]));
        assert_eq!(&out[4 + len + 4..], 1.5f32.to_le_bytes());
    }
}
