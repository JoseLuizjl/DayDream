//! Skin, eye and hair settings, and the tissue color model behind them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result, check_range};
use crate::model::Model;

macro_rules! appearance {
    ($( $(#[doc = $doc:literal])+ $field:ident : $kind:tt $args:tt = $default:expr ),+ $(,)?) => {
        /// Material settings of a character.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct Appearance { $( $(#[doc = $doc])+ pub $field: appearance!(@ty $kind), )+ }

        impl Default for Appearance {
            fn default() -> Self { Self { $( $field: appearance!(@new $kind $default), )+ } }
        }

        /// A partial change; omitted fields keep their value.
        #[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        pub struct AppearancePatch { $( $(#[doc = $doc])+ #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<appearance!(@ty $kind)>, )+ }

        impl Appearance {
            pub fn apply(&mut self, patch: &AppearancePatch) {
                $( if let Some(v) = &patch.$field { self.$field = v.clone(); } )+
            }

            pub fn validate(&self, model: &Model) -> Result<()> {
                $( appearance!(@check $kind $args self model $field); )+
                Ok(())
            }

            /// Field name, minimum and maximum of every numeric setting.
            pub fn ranges() -> Vec<(&'static str, f32, f32)> {
                let mut out = Vec::new();
                $( appearance!(@range $kind $args out $field); )+
                out
            }
        }
    };
    (@ty num) => { f32 };
    (@ty name) => { String };
    (@new num $v:expr) => { $v };
    (@new name $v:expr) => { $v.to_owned() };
    (@check num ($min:expr, $max:expr) $s:ident $m:ident $f:ident) => { check_range(stringify!($f), $s.$f, $min, $max)?; };
    (@check name ($options:expr) $s:ident $m:ident $f:ident) => {
        let options: Vec<String> = $options($m);
        if !options.contains(&$s.$f) {
            return Err(Error::unknown(stringify!($f), &$s.$f, options.iter().map(String::as_str)));
        }
    };
    (@range num ($min:expr, $max:expr) $out:ident $f:ident) => { $out.push((stringify!($f), $min, $max)); };
    (@range name ($o:expr) $out:ident $f:ident) => {};
}

appearance! {
    /// Melanin concentration, from very light (0) to very dark (1) skin.
    skin_melanin: num (0.0, 1.0) = 0.3,
    /// Blood concentration near the surface; higher is rosier.
    skin_blood: num (0.0, 1.0) = 0.47,
    /// Yellow undertone.
    skin_carotene: num (0.0, 1.0) = 0.3,
    /// Contrast of natural color variation across the face.
    skin_variation: num (0.0, 1.5) = 1.0,
    /// Density of freckles.
    freckles: num (0.0, 1.0) = 0.0,
    /// Depth of pores and fine relief.
    skin_detail: num (0.0, 1.5) = 0.8,
    /// Oiliness; higher gives sharper highlights.
    skin_gloss: num (0.0, 1.0) = 0.45,
    /// Color intensity of the lips.
    lip_color: num (0.0, 1.0) = 0.5,
    /// Iris color name.
    eye_color: name (|_: &Model| eye_colors()) = "brown",
    /// Pupil diameter, from constricted to dilated.
    pupil_size: num (0.0, 1.0) = 0.4,
    /// Visible vessels in the white of the eye.
    sclera_redness: num (0.0, 1.0) = 0.25,
    /// Hairstyle preset, or "none".
    hair_style: name (|m: &Model| hair_styles(m)) = "none",
    /// Hair darkness, from platinum (0) to black (1).
    hair_melanin: num (0.0, 1.0) = 0.8,
    /// Red pigment in the hair.
    hair_redness: num (0.0, 1.0) = 0.25,
    /// Share of gray hairs.
    hair_gray: num (0.0, 1.0) = 0.0,
    /// Eyebrow preset, or "none".
    brow_style: name (|m: &Model| strand_styles(m, "brows")) = "natural",
    /// Share of eyebrow hairs that are kept.
    brow_density: num (0.0, 1.0) = 0.9,
    /// Eyelash length multiplier.
    lash_length: num (0.0, 1.6) = 1.0,
}

/// Iris colors as linear RGB for the outer and inner stroma.
pub const EYE_COLORS: [(&str, [f32; 3], [f32; 3]); 7] = [
    ("dark_brown", [0.040, 0.017, 0.008], [0.075, 0.032, 0.013]),
    ("brown", [0.105, 0.046, 0.018], [0.190, 0.085, 0.030]),
    ("amber", [0.260, 0.125, 0.034], [0.370, 0.190, 0.050]),
    ("hazel", [0.130, 0.110, 0.045], [0.260, 0.135, 0.042]),
    ("green", [0.105, 0.150, 0.085], [0.230, 0.185, 0.070]),
    ("blue", [0.085, 0.165, 0.270], [0.180, 0.255, 0.310]),
    ("gray", [0.150, 0.180, 0.205], [0.230, 0.245, 0.240]),
];

pub fn eye_colors() -> Vec<String> {
    EYE_COLORS.iter().map(|c| c.0.to_owned()).collect()
}

pub fn hair_styles(model: &Model) -> Vec<String> {
    std::iter::once("none".to_owned()).chain(model.hairstyles.iter().map(|h| h.id.clone())).collect()
}

pub fn strand_styles(model: &Model, kind: &str) -> Vec<String> {
    let ids = model.strands.iter().filter(|s| s.info.kind == kind);
    let ids = ids.map(|s| s.info.id.trim_start_matches("brow_").to_owned());
    std::iter::once("none".to_owned()).chain(ids).collect()
}

/// Per-texel tissue values read from the baked maps, all in 0..1.
#[derive(Debug, Clone, Copy)]
pub struct Tissue {
    pub blood: f32,
    pub melanin: f32,
    pub lips: f32,
    pub freckle: f32,
}

impl Appearance {
    /// Linear RGB skin color. `src/viewport/shaders/skin.ts` implements the
    /// same model on the GPU; keep both in step.
    pub fn skin_color(&self, t: Tissue) -> [f32; 3] {
        let vary = |v: f32, mean: f32| mean + (v - mean) * self.skin_variation;
        let freckle = t.freckle * self.freckles * (1.0 - 0.6 * self.skin_melanin);
        let m = (self.skin_melanin * (0.35 + 1.30 * vary(t.melanin, 0.5)) + 0.26 * freckle).max(0.0);
        let b = vary(t.blood, 0.36) * (0.45 + 1.15 * self.skin_blood) + 0.05 * freckle;
        let lip = t.lips * (0.35 + 0.95 * self.lip_color);
        let c = self.skin_carotene;
        std::array::from_fn(|i| {
            let melanin = m * [1.15, 1.90, 2.55][i] + m * m * m * [1.50, 1.20, 0.75][i];
            let blood = b * [0.16, 1.05, 0.92][i] + lip * [0.22, 1.02, 0.80][i];
            [0.905, 0.800, 0.715][i] * (-(melanin + blood + c * [0.0, 0.04, 0.42][i])).exp()
        })
    }

    /// Surface roughness from the baked gloss value.
    pub fn skin_roughness(&self, gloss: f32) -> f32 {
        (0.74 - gloss * (0.30 + 0.75 * self.skin_gloss)).clamp(0.22, 0.9)
    }

    /// Linear RGB hair color from its two pigments.
    pub fn hair_color(&self) -> [f32; 3] {
        let dark = self.hair_melanin * self.hair_melanin * 7.5;
        let red = self.hair_redness * 1.6 * (1.0 - 0.45 * self.hair_melanin);
        std::array::from_fn(|i| {
            [0.72, 0.62, 0.46][i] * (-(dark * [0.42, 0.70, 1.15][i] + red * [0.15, 0.95, 1.75][i])).exp()
        })
    }

    pub fn iris_color(&self) -> ([f32; 3], [f32; 3]) {
        let found = EYE_COLORS.iter().find(|c| c.0 == self.eye_color).unwrap_or(&EYE_COLORS[1]);
        (found.1, found.2)
    }
}
