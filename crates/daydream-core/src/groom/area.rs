//! Where hair grows on the template head, and how roots are spread there.

use std::sync::{Arc, Mutex, PoisonError};

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::noise::unit;
use crate::model::{Model, smoothstep};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Scalp,
    Brows,
    Lashes,
    Mustache,
    Beard,
    Sideburns,
    /// Peach fuzz on the face.
    Face,
    /// Neck, shoulders and chest.
    Body,
    /// Fur over the whole surface.
    Pelt,
}

impl Area {
    pub const ALL: [Self; 9] =
        [Self::Scalp, Self::Brows, Self::Lashes, Self::Mustache, Self::Beard, Self::Sideburns, Self::Face, Self::Body, Self::Pelt];

    pub fn id(self) -> &'static str {
        match self {
            Self::Scalp => "scalp",
            Self::Brows => "brows",
            Self::Lashes => "lashes",
            Self::Mustache => "mustache",
            Self::Beard => "beard",
            Self::Sideburns => "sideburns",
            Self::Face => "face",
            Self::Body => "body",
            Self::Pelt => "pelt",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Strands drawn at density 1, and the hairs they stand for.
    pub fn strands(self) -> (usize, f32) {
        match self {
            Self::Scalp => (16_000, 110_000.0),
            Self::Brows | Self::Lashes => (1_600, 1_600.0),
            Self::Mustache => (2_200, 3_000.0),
            Self::Beard => (9_000, 16_000.0),
            Self::Sideburns => (1_800, 3_000.0),
            Self::Face => (40_000, 60_000.0),
            Self::Body => (9_000, 9_000.0),
            Self::Pelt => (60_000, 400_000.0),
        }
    }

    /// Hair density per template vertex, 0..1.
    pub fn mask(self, model: &Model) -> Vec<f32> {
        if self == Self::Scalp {
            return model.scalp.iter().map(|s| *s as f32 / 255.0).collect();
        }
        let skip = ["mouth_sock", "eye_sockets", "ears"].map(|r| model.region(r).unwrap_or(u8::MAX));
        let nose = model.region("nose_region").unwrap_or(u8::MAX);
        let mut skin = vec![false; model.vertex_count()];
        for (k, t) in model.triangles.iter().enumerate().filter(|(k, _)| model.is_skin(*k)) {
            debug_assert!(model.is_skin(k));
            t.iter().for_each(|v| skin[*v as usize] = true);
        }
        (0..model.vertex_count())
            .map(|v| {
                let region = model.region[v];
                if !skin[v] || skip.contains(&region) {
                    return 0.0;
                }
                let p = model.positions[v] * 1000.0;
                let eyes = model.eye_center.iter().map(|c| p.distance(*c * 1000.0)).fold(f32::MAX, f32::min);
                self.density(p, region == nose) * smoothstep(17.0, 22.0, eyes)
            })
            .collect()
    }

    /// Density at a template position in millimeters.
    fn density(self, p: Vec3, nose: bool) -> f32 {
        let (x, y, z) = (p.x.abs(), p.y, p.z);
        // Upper and lower border of the lips.
        let above_lips = y - lerp_table(x, &[(0.0, 241.5), (6.0, 242.0), (18.0, 238.0), (27.0, 231.5), (40.0, 228.0)]);
        let below_lips = lerp_table(x, &[(0.0, 218.0), (12.0, 219.5), (20.0, 223.0), (27.0, 230.5), (40.0, 236.0)]) - y;
        let lips = if x < 33.0 && z > 100.0 { above_lips.max(below_lips) } else { 10.0 };
        let off_lips = smoothstep(0.0, 1.8, lips);
        match self {
            Self::Mustache => {
                let side = smoothstep(33.0, 27.0, x);
                off_lips * side * smoothstep(0.0, 2.0, above_lips) * smoothstep(254.0, 250.0, y) * on(z > 105.0 && !nose)
            }
            Self::Beard => {
                let top = lerp_table(z, &[(38.0, 285.0), (55.0, 276.0), (72.0, 257.0), (92.0, 243.0), (112.0, 233.0), (122.0, 229.0)]);
                let top = if x < 27.0 && z > 95.0 { 236.0 } else { top };
                let bottom = lerp_table(z, &[(30.0, 206.0), (45.0, 190.0), (65.0, 172.0), (90.0, 162.0), (110.0, 160.0)]);
                let cheek = smoothstep(top + 2.0, top - 6.0, y);
                let below = if x < 27.0 && z > 95.0 { smoothstep(0.0, 2.0, below_lips) } else { 1.0 };
                // The skin beside the soul patch is nearly bare.
                let bare = 1.0 - 0.75 * smoothstep(5.0, 9.0, x) * smoothstep(20.0, 15.0, x) * smoothstep(8.0, 4.0, below_lips);
                off_lips * cheek * below * bare * smoothstep(bottom, bottom + 9.0, y) * smoothstep(30.0, 38.0, z) * on(!nose)
            }
            Self::Sideburns => {
                on(x > 58.0)
                    * smoothstep(34.0, 38.0, z)
                    * smoothstep(64.0, 56.0, z)
                    * smoothstep(262.0, 272.0, y)
                    * smoothstep(338.0, 328.0, y)
            }
            Self::Face => {
                let jaw = 0.45 + 0.55 * smoothstep(290.0, 235.0, y);
                off_lips
                    * jaw
                    * smoothstep(150.0, 185.0, y)
                    * smoothstep(358.0, 340.0, y)
                    * smoothstep(20.0, 40.0, z)
                    * if nose { 0.35 } else { 1.0 }
            }
            Self::Body => {
                let chest = smoothstep(95.0, 20.0, x) * smoothstep(118.0, 75.0, y) * smoothstep(-10.0, 40.0, z);
                smoothstep(165.0, 120.0, y) * (0.03 + 0.97 * chest)
            }
            Self::Pelt => {
                let muzzle = if nose { smoothstep(292.0, 306.0, y) } else { 1.0 };
                off_lips * muzzle
            }
            Self::Scalp | Self::Brows | Self::Lashes => 0.0,
        }
    }
}

fn on(yes: bool) -> f32 {
    f32::from(yes)
}

/// Piecewise linear curve through `(x, y)` pairs.
pub(super) fn lerp_table(x: f32, table: &[(f32, f32)]) -> f32 {
    let last = table[table.len() - 1];
    if x <= table[0].0 {
        return table[0].1;
    }
    table.windows(2).find(|w| x <= w[1].0).map_or(last.1, |w| w[0].1 + (w[1].1 - w[0].1) * (x - w[0].0) / (w[1].0 - w[0].0))
}

#[derive(Debug, Clone, Copy)]
pub struct Root {
    pub triangle: [u16; 3],
    pub bary: [f32; 3],
    pub position: Vec3,
    pub normal: Vec3,
}

/// Roots of an area and its hairy surface in square meters.
pub struct Sown {
    pub roots: Vec<Root>,
    pub surface: f32,
}

/// Roots kept from earlier calls, newest first.
pub type Beds = Mutex<Vec<((Area, usize, u32), Arc<Sown>)>>;
const BEDS: usize = 12;

/// Like [`scatter`] over a whole area. Remembers recent results because most
/// settings of a group leave the roots alone.
pub fn sown(model: &Model, area: Area, count: usize, seed: u32) -> Arc<Sown> {
    let key = (area, count, seed);
    let mut beds = model.beds.lock().unwrap_or_else(PoisonError::into_inner);
    let bed = match beds.iter().position(|(k, _)| *k == key) {
        Some(i) => beds.remove(i).1,
        None => {
            let (roots, surface) = scatter(model, &area.mask(model), count, seed);
            Arc::new(Sown { roots, surface })
        }
    };
    beds.insert(0, (key, bed.clone()));
    beds.truncate(BEDS);
    bed
}

/// Evenly spread roots. Any prefix covers the whole area, so fewer strands
/// are an even thinning. Also returns the hairy surface in square meters.
pub fn scatter(model: &Model, mask: &[f32], count: usize, seed: u32) -> (Vec<Root>, f32) {
    let p = &model.positions;
    let mut sum = 0.0f64;
    let mut cdf = Vec::new();
    for (k, t) in model.triangles.iter().enumerate().filter(|(k, _)| model.is_skin(*k)) {
        let [a, b, c] = t.map(usize::from);
        let share = (mask[a] + mask[b] + mask[c]) / 3.0;
        if share > 0.004 {
            sum += f64::from((p[b] - p[a]).cross(p[c] - p[a]).length() * 0.5 * share);
            cdf.push((sum, k));
        }
    }
    let area = sum as f32;
    if cdf.is_empty() || count == 0 {
        return (Vec::new(), area);
    }
    let mut out: Vec<Root> = Vec::with_capacity(count);
    let mut spacing = 0.66 * (area / count as f32).sqrt();
    let cell = spacing;
    // Buckets of root indices, chained; hash collisions only cost time.
    let mask_bits = (count * 2).next_power_of_two() - 1;
    let mut head = vec![u32::MAX; mask_bits + 1];
    let mut next: Vec<u32> = Vec::with_capacity(count);
    let key = |c: [i32; 3]| super::noise::hash(c[0] as u32, c[1] as u32, c[2] as u32) as usize & mask_bits;
    let mut tries = 0u32;
    while out.len() < count {
        tries += 1;
        if tries.is_multiple_of(count as u32 * 4) {
            spacing *= 0.85;
        }
        let at = f64::from(unit(seed, tries, 0)) * sum;
        let (_, k) = cdf[cdf.partition_point(|c| c.0 < at).min(cdf.len() - 1)];
        let t = model.triangles[k];
        let [a, b, c] = t.map(usize::from);
        let (mut u, mut v) = (unit(seed, tries, 1), unit(seed, tries, 2));
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let q = p[a] * (1.0 - u - v) + p[b] * u + p[c] * v;
        let c0 = (q / cell).floor().as_ivec3().to_array();
        let near = (0..27).any(|n| {
            let mut i = head[key([c0[0] + n % 3 - 1, c0[1] + n / 3 % 3 - 1, c0[2] + n / 9 - 1])];
            while i != u32::MAX {
                if out[i as usize].position.distance_squared(q) < spacing * spacing {
                    return true;
                }
                i = next[i as usize];
            }
            false
        });
        if near {
            continue;
        }
        let slot = key(c0);
        next.push(head[slot]);
        head[slot] = out.len() as u32;
        let normal = (p[b] - p[a]).cross(p[c] - p[a]).normalize_or(Vec3::Y);
        out.push(Root { triangle: t, bary: [1.0 - u - v, u, v], position: q, normal });
    }
    (out, area)
}
