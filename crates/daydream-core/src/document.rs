//! The editable character. Identity, expression, sculpt and hair are
//! independent layers: changing one never rewrites another.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::appearance::Appearance;
use crate::groom::Groom;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Configuration {
    Head,
    HeadNeck,
    #[default]
    HeadShoulders,
}

impl Configuration {
    pub fn id(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::HeadNeck => "head_neck",
            Self::HeadShoulders => "head_shoulders",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub preset: String,
    /// Statistical shape components, in standard deviations.
    pub components: Arc<Vec<f32>>,
    /// Named parameters as `[left, right]`; only non-zero values are stored.
    #[serde(default)]
    pub parameters: BTreeMap<String, [f32; 2]>,
    /// Rig handle offsets in meters.
    #[serde(default)]
    pub handles: BTreeMap<String, Vec3>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    /// Blendshape weights in 0..1; only non-zero values are stored.
    #[serde(default)]
    pub weights: BTreeMap<String, f32>,
    /// Gaze in degrees: positive yaw looks to the character's left, positive
    /// pitch looks up.
    #[serde(default)]
    pub gaze: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sculpt {
    pub enabled: bool,
    pub strength: f32,
    /// Displacement per model vertex. Saved separately as binary data.
    #[serde(skip)]
    pub delta: Arc<Vec<Vec3>>,
}

impl Sculpt {
    pub fn empty(vertices: usize) -> Self {
        Self { enabled: true, strength: 1.0, delta: Arc::new(vec![Vec3::ZERO; vertices]) }
    }

    pub fn is_empty(&self) -> bool {
        self.delta.iter().all(|d| *d == Vec3::ZERO)
    }

    pub fn amount(&self) -> f32 {
        if self.enabled { self.strength } else { 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub name: String,
    pub configuration: Configuration,
    pub identity: Identity,
    pub expression: Expression,
    pub sculpt: Sculpt,
    pub appearance: Appearance,
    #[serde(default)]
    pub hair: Groom,
}
