//! The immutable head model: topology, bases, rig handles and accessories.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::appearance::Appearance;
use crate::asset::Pack;
use crate::document::Configuration;
use crate::error::{Error, Result};
use crate::groom::area::Beds;
use crate::groom::field::{Field, exterior};
use crate::groom::styles::Choice;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ParameterInfo {
    pub id: String,
    pub label: String,
    pub group: String,
    /// Left and right can differ.
    pub sided: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Center,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HandleInfo {
    pub id: String,
    pub label: String,
    pub group: String,
    pub side: Side,
    pub mirror: String,
    /// Longest offset from the resting position, in meters.
    pub limit: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StrandInfo {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub strands: usize,
    pub points: usize,
}

#[derive(Debug, Clone, Deserialize)]
struct PresetMeta {
    id: String,
    label: String,
    appearance: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct Meta {
    vertices: usize,
    render_vertices: usize,
    parts: Vec<String>,
    identity: Vec<String>,
    expressions: Vec<String>,
    parameters: Vec<ParameterInfo>,
    handles: Vec<HandleInfo>,
    regions: Vec<String>,
    strands: Vec<StrandInfo>,
    presets: Vec<PresetMeta>,
}

/// Sparse displacement fields sharing one index buffer.
pub struct ShapeSet {
    start: Vec<u32>,
    index: Vec<u16>,
    delta: Vec<Vec3>,
}

impl ShapeSet {
    fn load(pack: &Pack, name: &str) -> Result<Self> {
        let start = pack.array::<u32>(&format!("{name}.start"))?;
        let index = pack.array::<u16>(&format!("{name}.index"))?;
        let raw = pack.rows::<i16, 3>(&format!("{name}.delta"))?;
        let scale = pack.array::<f32>(&format!("{name}.scale"))?;
        let mut delta = Vec::with_capacity(raw.len());
        for (k, s) in scale.iter().enumerate() {
            let range = start[k] as usize..start[k + 1] as usize;
            delta.extend(raw[range].iter().map(|d| Vec3::new(d[0] as f32, d[1] as f32, d[2] as f32) * *s));
        }
        Ok(Self { start, index, delta })
    }

    pub fn shape(&self, k: usize) -> impl Iterator<Item = (usize, Vec3)> + '_ {
        let range = self.start[k] as usize..self.start[k + 1] as usize;
        self.index[range.clone()].iter().map(|i| *i as usize).zip(self.delta[range].iter().copied())
    }

    pub fn at(&self, k: usize, vertex: usize) -> Vec3 {
        let range = self.start[k] as usize..self.start[k + 1] as usize;
        match self.index[range.clone()].binary_search(&(vertex as u16)) {
            Ok(i) => self.delta[range.start + i],
            Err(_) => Vec3::ZERO,
        }
    }
}

pub struct Handle {
    pub info: HandleInfo,
    pub vertex: usize,
    pub field: Vec<(u16, f32)>,
}

/// Keeps a lid vertex outside the eyeball.
pub struct LidGuard {
    pub vertex: usize,
    pub ratio: f32,
    pub eye: usize,
}

/// Lashes or brows rooted in skin triangles.
pub struct Strands {
    pub info: StrandInfo,
    pub root: Vec<[u16; 3]>,
    pub bary: Vec<[f32; 3]>,
    pub offset: Vec<[f32; 3]>,
    pub width: Vec<f32>,
}

pub struct Preset {
    pub id: String,
    pub label: String,
    pub components: Vec<f32>,
    pub appearance: Appearance,
    pub hair: Choice,
}

/// Vertices as drawn: a blend of two model vertices plus a texture coordinate.
pub struct RenderVertices {
    pub a: Vec<u16>,
    pub b: Vec<u16>,
    pub t: Vec<f32>,
    pub uv: Vec<[f32; 2]>,
}

pub struct ConfigurationIndex {
    pub skin: Vec<[u16; 3]>,
    pub bust: Vec<[u16; 3]>,
    pub cap: Vec<[u16; 3]>,
}

pub struct Model {
    pub directory: PathBuf,
    pub positions: Vec<Vec3>,
    pub mirror: Vec<u16>,
    pub triangles: Vec<[u16; 3]>,
    pub triangle_part: Vec<u8>,
    /// Model edges that only exist because quads were split.
    pub diagonals: Vec<[u16; 2]>,
    pub parts: Vec<String>,
    pub identity_names: Vec<String>,
    pub(crate) identity_basis: Vec<i16>,
    pub(crate) identity_scale: Vec<f32>,
    pub expression_names: Vec<String>,
    pub expressions: ShapeSet,
    pub parameter_info: Vec<ParameterInfo>,
    pub parameters: ShapeSet,
    pub handles: Vec<Handle>,
    pub sculpt_limit: Vec<f32>,
    pub lids: Vec<LidGuard>,
    pub eye_center: [Vec3; 2],
    pub region: Vec<u8>,
    pub regions: Vec<String>,
    /// Enamel share and closeness to the lips, for teeth and gums.
    pub mouth_tint: Vec<[u8; 2]>,
    /// Hair density on the scalp.
    pub scalp: Vec<u8>,
    pub strands: Vec<Strands>,
    pub presets: Vec<Preset>,
    /// Skin vertices spread over the surface that carry guides with them.
    pub anchors: Vec<u16>,
    skin_field: OnceLock<Field>,
    pub(crate) beds: Beds,
    pub render: RenderVertices,
    pub configurations: [ConfigurationIndex; 3],
    pub part_index: Vec<Vec<[u16; 3]>>,
    /// Share of a two-sided parameter taken from the left value.
    pub left_share: Vec<f32>,
    neighbor_start: Vec<u32>,
    neighbor: Vec<u16>,
}

pub const PART_SKIN: u8 = 0;
pub const PART_BUST: u8 = 1;
pub const PART_EYE: [u8; 2] = [2, 3];
pub const PART_CORNEA: [u8; 2] = [4, 5];
pub const PART_TEETH_UPPER: u8 = 6;
pub const PART_TEETH_LOWER: u8 = 7;
pub const PART_TONGUE: u8 = 8;

impl Model {
    pub fn load(directory: &Path) -> Result<Self> {
        let read = |path: PathBuf| {
            std::fs::read(&path).map_err(|e| Error::Asset(path.display().to_string(), e.to_string()))
        };
        let pack = Pack::parse("head.dda", &read(directory.join("head.dda"))?)?;
        let meta: Meta = pack.meta()?;
        let vec3 = |rows: Vec<[f32; 3]>| rows.into_iter().map(Vec3::from).collect::<Vec<_>>();
        let positions = vec3(pack.rows("positions")?);
        let triangles = pack.rows::<u16, 3>("triangles")?;

        let start = pack.array::<u32>("handle.start")?;
        let index = pack.array::<u16>("handle.index")?;
        let weight = pack.array::<f32>("handle.weight")?;
        let vertex = pack.array::<u16>("handle.vertex")?;
        let handles = meta
            .handles
            .into_iter()
            .enumerate()
            .map(|(k, info)| {
                let range = start[k] as usize..start[k + 1] as usize;
                let field = index[range.clone()].iter().copied().zip(weight[range].iter().copied()).collect();
                Handle { info, vertex: vertex[k] as usize, field }
            })
            .collect();

        let lids = pack
            .array::<u16>("lid.index")?
            .into_iter()
            .zip(pack.array::<f32>("lid.ratio")?)
            .zip(pack.array::<u8>("lid.eye")?)
            .map(|((v, ratio), eye)| LidGuard { vertex: v as usize, ratio, eye: eye as usize })
            .collect();

        let strands = meta
            .strands
            .into_iter()
            .map(|info| {
                let key = |field: &str| format!("strands.{}.{field}", info.id);
                Ok(Strands {
                    root: pack.rows(&key("root"))?,
                    bary: pack.rows(&key("bary"))?,
                    offset: pack.rows(&key("offset"))?,
                    width: pack.array(&key("width"))?,
                    info,
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let components = meta.identity.len();
        let coefficients = pack.array::<f32>("preset.identity")?;
        let presets = meta
            .presets
            .into_iter()
            .enumerate()
            .map(|(k, mut p)| {
                let bad = |e: serde_json::Error| Error::Asset("head.dda".into(), format!("preset {}: {e}", p.id));
                let hair = Choice::take(&mut p.appearance).map_err(bad)?;
                let appearance = serde_json::from_value(serde_json::Value::Object(p.appearance)).map_err(bad)?;
                let row = coefficients[k * components..(k + 1) * components].to_vec();
                Ok(Preset { id: p.id, label: p.label, components: row, appearance, hair })
            })
            .collect::<Result<Vec<_>>>()?;

        let config = |c: Configuration| -> Result<ConfigurationIndex> {
            let key = |part: &str| format!("index.{}.{part}", c.id());
            Ok(ConfigurationIndex {
                skin: pack.rows(&key("skin"))?,
                bust: pack.rows(&key("bust"))?,
                cap: pack.rows(&key("cap"))?,
            })
        };
        let configurations = [
            config(Configuration::Head)?,
            config(Configuration::HeadNeck)?,
            config(Configuration::HeadShoulders)?,
        ];
        let mut part_index = vec![Vec::new(); 2];
        for part in &meta.parts[2..] {
            part_index.push(pack.rows(&format!("index.{part}"))?);
        }

        let eyes = vec3(pack.rows("eye.center")?);
        let (neighbor_start, neighbor) = adjacency(positions.len(), &triangles);
        let left_share = positions.iter().map(|p| smoothstep(-0.008, 0.008, p.x)).collect();

        let mut model = Self {
            directory: directory.to_owned(),
            mirror: pack.array("mirror")?,
            triangle_part: pack.array("triangle_part")?,
            diagonals: pack.rows("diagonals")?,
            identity_basis: pack.array("identity.basis")?,
            identity_scale: pack.array("identity.scale")?,
            identity_names: meta.identity,
            expressions: ShapeSet::load(&pack, "expression")?,
            expression_names: meta.expressions,
            parameters: ShapeSet::load(&pack, "parameter")?,
            parameter_info: meta.parameters,
            handles,
            sculpt_limit: pack.array("sculpt_limit")?,
            lids,
            eye_center: [eyes[0], eyes[1]],
            region: pack.array("region")?,
            regions: meta.regions,
            mouth_tint: pack.rows("mouth_tint")?,
            scalp: pack.array("scalp")?,
            strands,
            presets,
            anchors: Vec::new(),
            skin_field: OnceLock::new(),
            beds: Beds::default(),
            render: RenderVertices {
                a: pack.array("render.a")?,
                b: pack.array("render.b")?,
                t: pack.array("render.t")?,
                uv: pack.rows("render.uv")?,
            },
            configurations,
            part_index,
            parts: meta.parts,
            left_share,
            neighbor_start,
            neighbor,
            positions,
            triangles,
        };
        if model.positions.len() != meta.vertices || model.render.a.len() != meta.render_vertices {
            return Err(Error::Asset("head.dda".into(), "vertex counts do not match the header".into()));
        }
        model.anchors = spread(&model.positions, &exterior(&model), ANCHORS);
        Ok(model)
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn neighbors(&self, v: usize) -> &[u16] {
        &self.neighbor[self.neighbor_start[v] as usize..self.neighbor_start[v + 1] as usize]
    }

    pub fn preset(&self, id: &str) -> Result<&Preset> {
        let valid = || self.presets.iter().map(|p| p.id.as_str());
        self.presets.iter().find(|p| p.id == id).ok_or_else(|| Error::unknown("preset", id, valid()))
    }

    pub fn parameter(&self, id: &str) -> Result<usize> {
        let valid = || self.parameter_info.iter().map(|p| p.id.as_str());
        self.parameter_info.iter().position(|p| p.id == id).ok_or_else(|| Error::unknown("parameter", id, valid()))
    }

    pub fn handle(&self, id: &str) -> Result<usize> {
        let valid = || self.handles.iter().map(|h| h.info.id.as_str());
        self.handles.iter().position(|h| h.info.id == id).ok_or_else(|| Error::unknown("rig handle", id, valid()))
    }

    pub fn expression(&self, id: &str) -> Option<usize> {
        self.expression_names.iter().position(|n| n == id)
    }

    pub fn region(&self, id: &str) -> Result<u8> {
        let valid = || self.regions.iter().map(String::as_str);
        let found = self.regions.iter().position(|n| n == id || n.strip_suffix("_region") == Some(id));
        found.map(|i| i as u8).ok_or_else(|| Error::unknown("region", id, valid()))
    }

    /// Distance to the skin of the template head.
    pub fn skin_field(&self) -> &Field {
        self.skin_field.get_or_init(|| Field::new(self, &self.positions))
    }

    pub fn is_skin(&self, triangle: usize) -> bool {
        self.triangle_part[triangle] <= PART_BUST
    }
}

const ANCHORS: usize = 200;

/// A subset of vertices, each as far as possible from those before it.
fn spread(p: &[Vec3], from: &[u16], count: usize) -> Vec<u16> {
    let mut away = vec![f32::MAX; from.len()];
    let mut out = Vec::with_capacity(count);
    let mut next = 0;
    while out.len() < count.min(from.len()) {
        out.push(from[next]);
        let at = p[from[next] as usize];
        away.iter_mut().zip(from).for_each(|(d, v)| *d = d.min(p[*v as usize].distance_squared(at)));
        next = (0..from.len()).max_by(|a, b| away[*a].total_cmp(&away[*b])).unwrap_or(0);
    }
    out
}

fn adjacency(count: usize, triangles: &[[u16; 3]]) -> (Vec<u32>, Vec<u16>) {
    let mut lists = vec![Vec::<u16>::with_capacity(8); count];
    for t in triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            lists[a as usize].push(b);
            lists[b as usize].push(a);
        }
    }
    let mut start = Vec::with_capacity(count + 1);
    let mut flat = Vec::new();
    start.push(0);
    for mut list in lists {
        list.sort_unstable();
        list.dedup();
        flat.extend(list);
        start.push(flat.len() as u32);
    }
    (start, flat)
}

pub(crate) fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
