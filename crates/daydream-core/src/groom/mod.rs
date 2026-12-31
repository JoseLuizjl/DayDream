//! Hair and fur. A character has a list of groups; each owns guide curves
//! and the settings that turn them into strands.
//!
//! Guides are the edited data. Render strands, exported ribbons and simulated
//! motion are all derived from them.

pub mod area;
pub mod brush;
pub mod carry;
pub mod edit;
pub mod field;
pub mod light;
pub mod live;
mod near;
mod noise;
pub mod sim;
pub mod strands;
pub mod styles;

use std::sync::Arc;

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use area::Area;

use crate::error::{Error, Result, check_range};
use crate::model::Model;

/// Declares a block of numeric settings, its partial update and its ranges.
macro_rules! settings {
    ($(#[$meta:meta])* $name:ident, $patch:ident { $( $(#[doc = $doc:literal])+ $field:ident: ($min:expr, $max:expr) = $default:expr ),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name { $( $(#[doc = $doc])+ pub $field: f32, )+ }

        impl Default for $name {
            fn default() -> Self { Self { $( $field: $default, )+ } }
        }

        /// A partial change; omitted fields keep their value.
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        pub struct $patch { $( $(#[doc = $doc])+ #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<f32>, )+ }

        impl $name {
            pub fn apply(&mut self, patch: &$patch) {
                $( if let Some(v) = patch.$field { self.$field = v; } )+
            }
            pub fn validate(&self) -> Result<()> {
                $( check_range(stringify!($field), self.$field, $min, $max)?; )+
                Ok(())
            }
            /// Name, minimum, maximum and default of every setting.
            pub const RANGES: &'static [(&'static str, f32, f32, f32)] = &[$( (stringify!($field), $min, $max, $default), )+];
        }
    };
}

settings! {
    /// How strands are made from the guides.
    Shape, ShapePatch {
        /// Number of strands relative to a natural amount.
        density: (0.0, 2.0) = 1.0,
        /// Length relative to the guides.
        length: (0.1, 2.0) = 1.0,
        /// How unevenly strands end.
        length_variation: (0.0, 1.0) = 0.15,
        /// Diameter of one hair in millimeters. Human hair is 0.04 to 0.12.
        thickness: (0.01, 0.4) = 0.07,
        /// How much strands narrow towards the tip.
        taper: (0.0, 1.0) = 0.6,
        /// Depth of the hair above the guides, in millimeters.
        volume: (0.0, 40.0) = 4.0,
        /// How strongly strands gather into locks.
        clump: (0.0, 1.0) = 0.45,
        /// Width of a lock at the root in millimeters.
        clump_size: (1.0, 60.0) = 9.0,
        /// Amount of curl. 0 is straight.
        curl: (0.0, 1.0) = 0.0,
        /// Width of a curl in millimeters.
        curl_diameter: (1.0, 40.0) = 8.0,
        /// Length along the hair of one turn in millimeters. Short pitch with a small diameter gives coils.
        curl_pitch: (2.0, 150.0) = 25.0,
        /// Where along the strand curls begin.
        curl_start: (0.0, 0.9) = 0.1,
        /// 0 is a round curl, 1 a flat wave.
        curl_flatness: (0.0, 1.0) = 0.0,
        /// How well neighbouring strands curl in step.
        curl_lock: (0.0, 1.0) = 0.75,
        /// Skipped turns and changes of direction, as in coily hair.
        curl_breaks: (0.0, 1.0) = 0.0,
        /// Fine irregularity of every strand.
        frizz: (0.0, 1.0) = 0.15,
        /// Share of strands that leave the hairstyle.
        flyaways: (0.0, 1.0) = 0.08,
        /// Width of a braid, twist or lock in millimeters.
        weave_diameter: (2.0, 60.0) = 16.0,
        /// Length of one crossing pattern in millimeters.
        weave_pitch: (5.0, 150.0) = 42.0,
    }
}

settings! {
    /// Fiber color and surface.
    Material, MaterialPatch {
        /// Pigment, from white (0) to black (1).
        melanin: (0.0, 1.0) = 0.8,
        /// Share of red pigment.
        redness: (0.0, 1.0) = 0.25,
        /// Share of hairs without pigment.
        gray: (0.0, 1.0) = 0.0,
        /// Coverage of the dye color.
        dye: (0.0, 1.0) = 0.0,
        /// Red channel of the dye.
        dye_red: (0.0, 1.0) = 0.45,
        /// Green channel of the dye.
        dye_green: (0.0, 1.0) = 0.08,
        /// Blue channel of the dye.
        dye_blue: (0.0, 1.0) = 0.16,
        /// Difference in pigment between strands.
        color_variation: (0.0, 1.0) = 0.35,
        /// Pigment at the root compared to the length; positive is darker.
        root_shade: (-1.0, 1.0) = 0.1,
        /// Pigment lost towards the tips.
        tip_fade: (0.0, 1.0) = 0.15,
        /// Width of highlights along the hair.
        roughness: (0.05, 1.0) = 0.3,
        /// Width of highlights around the hair.
        azimuthal_roughness: (0.05, 1.0) = 0.35,
        /// Tilt of the cuticle scales in degrees; separates the two highlights.
        cuticle_tilt: (0.0, 10.0) = 2.6,
        /// Water in the hair: darker, glossier, heavier and gathered in locks.
        wetness: (0.0, 1.0) = 0.0,
    }
}

settings! {
    /// Behavior in motion.
    Physics, PhysicsPatch {
        /// Resistance to bending. 0.35 is natural for human hair.
        stiffness: (0.0, 1.0) = 0.35,
        /// Pull back to the groomed shape, like styling product.
        hold: (0.0, 1.0) = 0.2,
        /// How quickly motion dies out.
        damping: (0.0, 1.0) = 0.3,
        /// Weight relative to normal gravity.
        gravity: (0.0, 2.0) = 1.0,
        /// How far curls can pull out and bounce back.
        bounce: (0.0, 1.0) = 0.5,
        /// Friction between strands, which makes them move together.
        friction: (0.0, 1.0) = 0.4,
        /// Resistance to losing volume.
        body: (0.0, 1.0) = 0.5,
        /// Distance kept from the skin in millimeters.
        clearance: (0.0, 10.0) = 1.5,
        /// Response to wind.
        wind: (0.0, 2.0) = 1.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weave {
    #[default]
    None,
    /// Two strands wound around each other.
    Twist,
    /// Three strands crossing.
    Braid,
    /// A matted round lock.
    Loc,
}

/// What carries the strands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Attach {
    /// Strands turn with the skin under their root. Right for short hair.
    Skin,
    /// Strands follow the guides, which can be simulated.
    #[default]
    Guides,
    /// Like guides, but strands start around the guide instead of on the skin,
    /// as in a ponytail.
    Tie,
}

/// Curves that define a hairstyle, in the space of the template head.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Guides {
    /// Points per guide.
    pub per: usize,
    pub root: Vec<[u16; 3]>,
    pub bary: Vec<[f32; 3]>,
    pub points: Vec<Vec3>,
    /// Brushed multipliers per guide, in the order of [`Paint`].
    pub paint: Vec<[f32; PAINTS]>,
}

pub const PAINTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Paint {
    Density,
    Curl,
    Clump,
    Frizz,
}

impl Guides {
    pub fn count(&self) -> usize {
        self.root.len()
    }
    pub fn guide(&self, k: usize) -> &[Vec3] {
        &self.points[k * self.per..(k + 1) * self.per]
    }
    pub fn paint(&self, k: usize, p: Paint) -> f32 {
        self.paint[k][p as usize]
    }

    fn validate(&self, vertices: usize) -> Result<()> {
        let n = self.count();
        let sizes = (2..=MAX_GUIDE_POINTS).contains(&self.per) && (1..=MAX_GUIDES).contains(&n);
        let lengths = self.bary.len() == n && self.paint.len() == n && self.points.len() == n * self.per;
        let values = self.root.iter().flatten().all(|v| (*v as usize) < vertices)
            && self.bary.iter().flatten().all(|b| b.is_finite() && (-0.01..=1.01).contains(b))
            && self.paint.iter().flatten().all(|p| p.is_finite() && (0.0..=4.0).contains(p))
            && self.points.iter().all(|p| p.is_finite() && p.length() < 3.0);
        if sizes && lengths && values { Ok(()) } else { Err(Error::Project("hair guides are damaged".into())) }
    }
}

pub const MAX_GUIDES: usize = 4096;
pub const MAX_GUIDE_POINTS: usize = 64;
pub const MAX_GROUPS: usize = 16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Unique within the character.
    pub id: String,
    pub name: String,
    pub area: Area,
    /// Preset the guides came from.
    pub style: String,
    pub visible: bool,
    pub seed: u32,
    pub attach: Attach,
    /// Every guide is one hair, as with brows and lashes.
    pub direct: bool,
    pub weave: Weave,
    pub simulate: bool,
    pub shape: Shape,
    pub material: Material,
    pub physics: Physics,
    /// Saved separately as binary data.
    #[serde(skip)]
    pub guides: Arc<Guides>,
}

/// A partial change of one group.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GroupPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// Variation of the random placement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attach: Option<Attach>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weave: Option<Weave>,
    /// Whether the group moves in simulation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulate: Option<bool>,
    #[serde(skip_serializing_if = "is_default")]
    pub shape: ShapePatch,
    #[serde(skip_serializing_if = "is_default")]
    pub material: MaterialPatch,
    #[serde(skip_serializing_if = "is_default")]
    pub physics: PhysicsPatch,
}

impl GroupPatch {
    /// Undo label: the setting when only one changes.
    pub fn label(&self) -> String {
        let Ok(serde_json::Value::Object(all)) = serde_json::to_value(self) else {
            return "Hair".into();
        };
        let mut names = all.into_iter().flat_map(|(k, v)| match v {
            serde_json::Value::Object(inner) => inner.into_iter().map(|(k, _)| k).collect(),
            _ => vec![k],
        });
        match (names.next(), names.next()) {
            (Some(only), None) => format!("Hair {}", only.replace('_', " ")),
            _ => "Hair".into(),
        }
    }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Group {
    pub fn apply(&mut self, p: &GroupPatch) -> Result<()> {
        if let Some(name) = &p.name {
            self.name = crate::command::check_name(name)?;
        }
        self.visible = p.visible.unwrap_or(self.visible);
        self.seed = p.seed.unwrap_or(self.seed);
        self.weave = p.weave.unwrap_or(self.weave);
        self.simulate = p.simulate.unwrap_or(self.simulate);
        if let Some(attach) = p.attach {
            if (attach == Attach::Tie) != (self.attach == Attach::Tie) {
                return Err(Error::Invalid("only styles with a tie can start strands around a guide".into()));
            }
            self.attach = attach;
        }
        self.shape.apply(&p.shape);
        self.material.apply(&p.material);
        self.physics.apply(&p.physics);
        self.shape.validate()?;
        self.material.validate()?;
        self.physics.validate()
    }

    /// Guides move on their own only when something other than the skin
    /// carries them.
    pub fn moves(&self) -> bool {
        self.simulate && self.visible && self.attach != Attach::Skin
    }

    /// Changes whenever the group would produce different strands.
    pub fn strand_key(&self) -> String {
        let settings = serde_json::to_vec(&(self.shape, self.material.wetness, self.seed, self.attach, self.direct, self.weave, self.area));
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |word: u32| hash = (hash ^ u64::from(word)).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
        settings.expect("settings always serialize").iter().for_each(|b| mix(u32::from(*b)));
        self.guides
            .points
            .iter()
            .flat_map(|p| p.to_array())
            .chain(self.guides.paint.iter().flatten().copied())
            .for_each(|f| mix(f.to_bits()));
        format!("{hash:016x}")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Groom {
    pub groups: Vec<Group>,
}

impl Groom {
    /// Groups named by id, by area, or "all".
    pub fn select(&self, name: &str) -> Result<Vec<usize>> {
        let area = Area::parse(name);
        let found: Vec<usize> = (0..self.groups.len())
            .filter(|k| {
                let g = &self.groups[*k];
                name == "all" || g.id == name || Some(g.area) == area
            })
            .collect();
        if found.is_empty() {
            let ids = self.groups.iter().map(|g| g.id.as_str()).chain(["all"]);
            return Err(Error::unknown("hair group", name, ids));
        }
        Ok(found)
    }

    pub fn group(&self, id: &str) -> Result<&Group> {
        let ids = || self.groups.iter().map(|g| g.id.as_str());
        self.groups.iter().find(|g| g.id == id).ok_or_else(|| Error::unknown("hair group", id, ids()))
    }

    pub fn in_area(&self, area: Area) -> impl Iterator<Item = &Group> {
        self.groups.iter().filter(move |g| g.area == area)
    }

    pub(crate) fn insert(&mut self, mut group: Group) -> Result<()> {
        if self.groups.len() >= MAX_GROUPS {
            return Err(Error::Invalid(format!("a character has at most {MAX_GROUPS} hair groups")));
        }
        let base = group.id.clone();
        let mut n = 2;
        while self.groups.iter().any(|g| g.id == group.id) {
            group.id = format!("{base}_{n}");
            n += 1;
        }
        self.groups.push(group);
        Ok(())
    }

    pub fn validate(&self, model: &Model) -> Result<()> {
        if self.groups.len() > MAX_GROUPS {
            return Err(Error::Project("too many hair groups".into()));
        }
        for (k, g) in self.groups.iter().enumerate() {
            let id = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            if g.id.is_empty() || g.id.len() > 40 || !g.id.chars().all(id) || self.groups[..k].iter().any(|o| o.id == g.id) {
                return Err(Error::Project("hair group ids are invalid".into()));
            }
            crate::command::check_name(&g.name)?;
            g.shape.validate()?;
            g.material.validate()?;
            g.physics.validate()?;
            g.guides.validate(model.vertex_count())?;
        }
        Ok(())
    }
}

impl Material {
    /// Absorption per fiber radius. Pigment curve and coefficients follow the
    /// melanin parametrization of d'Eon et al. 2011 and Chiang et al. 2016.
    pub fn absorption(&self) -> [f32; 3] {
        let amount = -(1.0 - self.melanin).max(1e-4).ln();
        let (dark, red) = (amount * (1.0 - self.redness), amount * self.redness);
        let dyed = [self.dye_red, self.dye_green, self.dye_blue].map(absorption_of);
        std::array::from_fn(|i| {
            let natural = dark * [0.506, 0.841, 1.653][i] + red * [0.343, 0.733, 1.924][i];
            natural + (dyed[i] - natural) * self.dye
        })
    }

    /// Linear RGB color of a dense volume of these fibers.
    pub fn color(&self) -> [f32; 3] {
        let gray = [0.62, 0.61, 0.59];
        let base = self.absorption().map(|a| (-VOLUME * a.sqrt()).exp());
        std::array::from_fn(|i| (base[i] + (gray[i] - base[i]) * self.gray) * (1.0 - 0.45 * self.wetness))
    }
}

/// `ln(color) / sqrt(absorption)` of a fiber volume at the default azimuthal
/// roughness (Chiang et al. 2016, equation 9).
const VOLUME: f32 = 5.87;

fn absorption_of(color: f32) -> f32 {
    let root = color.clamp(0.002, 0.99).ln() / VOLUME;
    root * root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dye_color_survives_the_round_trip() {
        let m = Material { dye: 1.0, dye_red: 0.5, dye_green: 0.2, dye_blue: 0.7, ..Default::default() };
        for (got, want) in m.color().iter().zip([0.5, 0.2, 0.7]) {
            assert!((got - want).abs() < 1e-3, "{got} is not {want}");
        }
    }

    #[test]
    fn more_pigment_is_darker() {
        let at = |melanin| Material { melanin, ..Default::default() }.color()[1];
        assert!(at(0.1) > at(0.4) && at(0.4) > at(0.8) && at(0.8) > at(0.98));
    }

    #[test]
    fn patches_only_touch_named_fields() {
        let mut s = Shape::default();
        s.apply(&serde_json::from_str(r#"{ "curl": 0.7 }"#).unwrap());
        assert_eq!(s, Shape { curl: 0.7, ..Default::default() });
        assert!(serde_json::from_str::<ShapePatch>(r#"{ "curly": 1 }"#).is_err());
    }
}
