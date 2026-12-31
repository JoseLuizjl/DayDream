//! Expression names, presets and the mapping from a document to blendshape
//! weights.

use std::collections::BTreeMap;

use crate::document::Expression;
use crate::error::{Error, Result, check_range};
use crate::model::Model;

pub const GAZE_YAW: f32 = 35.0;
pub const GAZE_PITCH: f32 = 25.0;

/// Shapes the gaze drives; they are not edited directly.
pub fn is_gaze_shape(name: &str) -> bool {
    name.starts_with("eyes_look_")
}

pub struct ExpressionPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub weights: &'static [(&'static str, f32)],
}

pub const PRESETS: &[ExpressionPreset] = &[
    ExpressionPreset { id: "smile", label: "Smile", weights: &[("lip_corner_puller", 0.62), ("cheek_raiser", 0.42), ("dimpler", 0.12), ("lid_tightener", 0.12)] },
    ExpressionPreset { id: "laugh", label: "Laugh", weights: &[("lip_corner_puller", 0.85), ("cheek_raiser", 0.75), ("jaw_drop", 0.36), ("upper_lip_raiser", 0.30), ("lower_lip_depressor", 0.22), ("lid_tightener", 0.30), ("outer_brow_raiser", 0.18)] },
    ExpressionPreset { id: "surprise", label: "Surprise", weights: &[("inner_brow_raiser", 0.85), ("outer_brow_raiser", 0.85), ("upper_lid_raiser", 0.75), ("jaw_drop", 0.42)] },
    ExpressionPreset { id: "anger", label: "Anger", weights: &[("brow_lowerer", 0.95), ("lid_tightener", 0.55), ("upper_lid_raiser", 0.25), ("nose_wrinkler", 0.35), ("lip_pressor", 0.60), ("lip_tightener", 0.45)] },
    ExpressionPreset { id: "sadness", label: "Sadness", weights: &[("inner_brow_raiser", 0.80), ("brow_lowerer", 0.35), ("lip_corner_depressor", 0.75), ("chin_raiser_b", 0.50), ("chin_raiser_t", 0.30), ("cheek_raiser", 0.18)] },
    ExpressionPreset { id: "disgust", label: "Disgust", weights: &[("nose_wrinkler", 0.85), ("upper_lip_raiser", 0.65), ("brow_lowerer", 0.45), ("cheek_raiser", 0.35), ("lip_corner_depressor", 0.30)] },
    ExpressionPreset { id: "shout", label: "Shout", weights: &[("jaw_drop", 0.88), ("upper_lip_raiser", 0.55), ("lower_lip_depressor", 0.55), ("lip_stretcher", 0.40), ("brow_lowerer", 0.70), ("nose_wrinkler", 0.50), ("cheek_raiser", 0.40), ("lid_tightener", 0.30)] },
    ExpressionPreset { id: "blink", label: "Blink", weights: &[("eyes_closed", 1.0)] },
    ExpressionPreset { id: "wink", label: "Wink", weights: &[("eyes_closed_l", 1.0), ("cheek_raiser_l", 0.55), ("lip_corner_puller_l", 0.45), ("lip_corner_puller_r", 0.15)] },
    ExpressionPreset { id: "squint", label: "Squint", weights: &[("lid_tightener", 0.95), ("cheek_raiser", 0.50), ("brow_lowerer", 0.30)] },
    ExpressionPreset { id: "kiss", label: "Kiss", weights: &[("lip_pucker", 0.85), ("lip_funneler", 0.15), ("eyes_closed", 0.15)] },
    ExpressionPreset { id: "puffed_cheeks", label: "Puffed cheeks", weights: &[("cheek_puff", 0.90), ("lip_pressor", 0.40)] },
    ExpressionPreset { id: "smirk", label: "Smirk", weights: &[("lip_corner_puller_l", 0.60), ("dimpler_l", 0.40), ("cheek_raiser_l", 0.20), ("outer_brow_raiser_l", 0.35)] },
];

/// Expand a name to blendshape indices. A name without a side covers both.
pub fn resolve(model: &Model, name: &str) -> Result<Vec<usize>> {
    let known = |n: &str| model.expression(n).filter(|_| !is_gaze_shape(n));
    if let Some(k) = known(name) {
        return Ok(vec![k]);
    }
    let suffixes = ["_l", "_r", "_lt", "_rt", "_lb", "_rb"];
    let found: Vec<_> = suffixes.iter().filter_map(|s| known(&format!("{name}{s}"))).collect();
    if found.is_empty() {
        let valid = model.expression_names.iter().map(String::as_str).filter(|n| !is_gaze_shape(n));
        return Err(Error::unknown("expression", name, valid));
    }
    Ok(found)
}

pub fn preset_weights(model: &Model, id: &str, intensity: f32) -> Result<BTreeMap<String, f32>> {
    check_range("intensity", intensity, 0.0, 1.0)?;
    let preset = PRESETS
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::unknown("expression preset", id, PRESETS.iter().map(|p| p.id)))?;
    let mut out = BTreeMap::new();
    for (name, weight) in preset.weights {
        for k in resolve(model, name)? {
            out.insert(model.expression_names[k].clone(), weight * intensity);
        }
    }
    Ok(out)
}

/// Dense weights including the lid motion that follows the gaze.
pub fn dense_weights(model: &Model, e: &Expression) -> Vec<f32> {
    let mut w = vec![0.0; model.expression_names.len()];
    for (name, value) in &e.weights {
        if let Some(k) = model.expression(name) {
            w[k] = *value;
        }
    }
    let [yaw, pitch] = e.gaze;
    let drive = [
        ("eyes_look_left", yaw / GAZE_YAW),
        ("eyes_look_right", -yaw / GAZE_YAW),
        ("eyes_look_up", pitch / GAZE_PITCH),
        ("eyes_look_down", -pitch / GAZE_PITCH),
    ];
    for (name, value) in drive {
        for side in ["l", "r"] {
            if let Some(k) = model.expression(&format!("{name}_{side}")) {
                // A closed lid has no gaze motion left to add.
                let closed = model.expression(&format!("eyes_closed_{side}")).map_or(0.0, |c| w[c]);
                w[k] = value.clamp(0.0, 1.0) * (1.0 - closed);
            }
        }
    }
    w
}
