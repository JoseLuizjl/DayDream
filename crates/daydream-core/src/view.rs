//! Camera, lighting and shading. Shared by all clients and saved with the
//! project, but not part of the undo history.

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::error::{Error, Result, check_range};
use crate::evaluate::Evaluator;
use crate::groom::edit::MAX_WIND;
use crate::groom::sim::Motion;
use crate::model::Model;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    /// Degrees around the head: 0 is the front, 90 the character's left.
    pub azimuth: f32,
    /// Degrees above the horizon.
    pub elevation: f32,
    /// Distance to the target in meters.
    pub distance: f32,
    /// Orbit center in meters.
    pub target: [f32; 3],
    /// Vertical field of view in degrees.
    pub fov: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CameraPreset {
    Front,
    LeftProfile,
    RightProfile,
    ThreeQuarterLeft,
    ThreeQuarterRight,
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    All,
    Face,
    Eyes,
    Nose,
    Mouth,
    Jaw,
    LeftEar,
    RightEar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightingPreset {
    Studio,
    Portrait,
    Butterfly,
    Rim,
    Overcast,
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lighting {
    pub preset: LightingPreset,
    /// Light intensity multiplier.
    pub intensity: f32,
    /// Degrees the rig is turned around the head.
    pub rotation: f32,
    /// Exposure compensation in stops.
    pub exposure: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shading {
    Realistic,
    Clay,
    Wireframe,
}

/// Hair motion preview.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct HairView {
    pub simulate: bool,
    pub motion: Motion,
    /// Wind speed in meters per second.
    pub wind: f32,
    /// 0 blows towards the face, 90 from the character's left.
    pub wind_direction: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub camera: Camera,
    pub lighting: Lighting,
    pub shading: Shading,
    #[serde(default)]
    pub hair: HairView,
}

/// Partial view change; omitted fields keep their value.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ViewPatch {
    pub preset: Option<CameraPreset>,
    pub focus: Option<Focus>,
    pub azimuth: Option<f32>,
    pub elevation: Option<f32>,
    pub distance: Option<f32>,
    pub target: Option<[f32; 3]>,
    pub fov: Option<f32>,
    pub lighting: Option<LightingPreset>,
    pub light_intensity: Option<f32>,
    pub light_rotation: Option<f32>,
    pub exposure: Option<f32>,
    pub shading: Option<Shading>,
    /// Simulate hair.
    pub simulate_hair: Option<bool>,
    /// Move the head to see hair in motion.
    pub motion: Option<Motion>,
    /// Wind speed in meters per second.
    pub wind: Option<f32>,
    /// 0 blows towards the face, 90 from the character's left.
    pub wind_direction: Option<f32>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            camera: Camera { azimuth: 22.0, elevation: 2.0, distance: 1.05, target: [0.0, 0.245, 0.02], fov: 26.0 },
            lighting: Lighting { preset: LightingPreset::Studio, intensity: 1.0, rotation: 0.0, exposure: 0.0 },
            shading: Shading::Realistic,
            hair: HairView::default(),
        }
    }
}

impl View {
    pub fn apply(&mut self, patch: &ViewPatch, model: &Model, doc: &Document, eval: &Evaluator) -> Result<()> {
        let mut next = self.clone();
        let c = &mut next.camera;
        if let Some(p) = patch.preset {
            c.elevation = 0.0;
            c.azimuth = match p {
                CameraPreset::Front => 0.0,
                CameraPreset::LeftProfile => 90.0,
                CameraPreset::RightProfile => -90.0,
                CameraPreset::ThreeQuarterLeft => 40.0,
                CameraPreset::ThreeQuarterRight => -40.0,
                CameraPreset::Back => 180.0,
            };
        }
        c.fov = patch.fov.unwrap_or(c.fov);
        check_range("fov", c.fov, 8.0, 80.0)?;
        if let Some(f) = patch.focus {
            let (center, radius) = frame(f, model, doc, eval);
            c.target = center.to_array();
            c.distance = radius / (c.fov.to_radians() * 0.5).sin();
        }
        c.azimuth = patch.azimuth.unwrap_or(c.azimuth);
        c.elevation = patch.elevation.unwrap_or(c.elevation);
        c.distance = patch.distance.unwrap_or(c.distance);
        c.target = patch.target.unwrap_or(c.target);
        let l = &mut next.lighting;
        l.preset = patch.lighting.unwrap_or(l.preset);
        l.intensity = patch.light_intensity.unwrap_or(l.intensity);
        l.rotation = patch.light_rotation.unwrap_or(l.rotation);
        l.exposure = patch.exposure.unwrap_or(l.exposure);
        next.shading = patch.shading.unwrap_or(next.shading);
        let h = &mut next.hair;
        h.simulate = patch.simulate_hair.unwrap_or(h.simulate);
        h.motion = patch.motion.unwrap_or(h.motion);
        h.wind = patch.wind.unwrap_or(h.wind);
        h.wind_direction = patch.wind_direction.unwrap_or(h.wind_direction);
        next.validate()?;
        *self = next;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        check_range("azimuth", self.camera.azimuth, -360.0, 360.0)?;
        check_range("elevation", self.camera.elevation, -85.0, 85.0)?;
        check_range("distance", self.camera.distance, 0.08, 5.0)?;
        check_range("fov", self.camera.fov, 8.0, 80.0)?;
        check_range("light_intensity", self.lighting.intensity, 0.0, 4.0)?;
        check_range("light_rotation", self.lighting.rotation, -360.0, 360.0)?;
        check_range("exposure", self.lighting.exposure, -4.0, 4.0)?;
        check_range("wind", self.hair.wind, 0.0, MAX_WIND)?;
        check_range("wind_direction", self.hair.wind_direction, -360.0, 360.0)?;
        if self.camera.target.iter().all(|t| t.is_finite() && t.abs() <= 2.0) {
            Ok(())
        } else {
            Err(Error::Invalid("camera target must be within 2 m of the origin".into()))
        }
    }
}

/// Center and radius of what a focus shows.
fn frame(focus: Focus, model: &Model, doc: &Document, eval: &Evaluator) -> (Vec3, f32) {
    let handle = |id: &str| model.handle(id).map_or(Vec3::ZERO, |h| eval.posed[model.handles[h].vertex]);
    let around = |ids: &[&str], margin: f32, floor: f32| {
        let pts: Vec<_> = ids.iter().map(|i| handle(i)).collect();
        let c = pts.iter().sum::<Vec3>() / pts.len() as f32;
        let r = pts.iter().map(|p| p.distance(c)).fold(0.0, f32::max);
        (c, (r * margin).max(floor))
    };
    let ear = |sign: f32| {
        let ears = model.region("ears").unwrap_or(255);
        let ids = || (0..model.vertex_count()).filter(|v| model.region[*v] == ears && model.positions[*v].x * sign > 0.0);
        let n = ids().count().max(1) as f32;
        (ids().map(|v| eval.posed[v]).sum::<Vec3>() / n, 0.050)
    };
    match focus {
        Focus::All => {
            let used = |v: &usize| crate::pick::inside(doc.configuration, model.positions[*v]);
            let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
            for v in (0..model.vertex_count()).filter(used) {
                lo = lo.min(eval.posed[v]);
                hi = hi.max(eval.posed[v]);
            }
            ((lo + hi) * 0.5, (hi - lo).length() * 0.5)
        }
        Focus::Face => around(&["forehead", "chin", "jaw_angle_l", "jaw_angle_r"], 1.15, 0.09),
        Focus::Eyes => around(&["eye_outer_l", "eye_outer_r", "brow_mid_l", "brow_mid_r"], 1.12, 0.04),
        Focus::Nose => around(&["nose_bridge", "nose_base", "nose_ala_l", "nose_ala_r"], 1.4, 0.03),
        Focus::Mouth => around(&["mouth_corner_l", "mouth_corner_r", "nose_base", "lip_lower_mid"], 1.35, 0.035),
        Focus::Jaw => around(&["jaw_angle_l", "jaw_angle_r", "chin"], 1.25, 0.06),
        Focus::LeftEar => ear(1.0),
        Focus::RightEar => ear(-1.0),
    }
}
