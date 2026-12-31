//! Binary glTF export with baked materials and expression morph targets.

use std::io::Cursor;
use std::path::Path;

use glam::{Mat3, Vec3};
use image::{ImageFormat, Rgb, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::{Value, json};

use crate::appearance::{Appearance, Tissue};
use crate::document::Document;
use crate::error::{Error, Result};
use crate::evaluate::{Evaluator, vertex_normals};
use crate::model::{
    Hairstyle, Model, PART_CORNEA, PART_EYE, PART_TEETH_LOWER, PART_TEETH_UPPER, PART_TONGUE, Strands, smoothstep as smooth,
};

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Include the expression blendshapes as morph targets.
    pub morphs: bool,
    /// Edge length of the baked skin maps.
    pub texture_size: u32,
    pub hair: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { morphs: true, texture_size: 2048, hair: true }
    }
}

#[derive(Default)]
struct Writer {
    body: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
}

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_BUFFER: u32 = 34963;

impl Writer {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.body.resize(self.body.len().next_multiple_of(4), 0);
        let mut view = json!({ "buffer": 0, "byteOffset": self.body.len(), "byteLength": bytes.len() });
        if let Some(t) = target {
            view["target"] = t.into();
        }
        self.body.extend(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(&mut self, value: Value) -> usize {
        self.accessors.push(value);
        self.accessors.len() - 1
    }

    fn vec3(&mut self, data: &[Vec3], bounds: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_array()).flat_map(f32::to_le_bytes).collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        let mut a = json!({ "bufferView": view, "componentType": 5126, "count": data.len(), "type": "VEC3" });
        if bounds {
            let (lo, hi) = bounds_of(data);
            a["min"] = json!(lo.to_array());
            a["max"] = json!(hi.to_array());
        }
        self.accessor(a)
    }

    fn vec2(&mut self, data: &[[f32; 2]]) -> usize {
        let bytes: Vec<u8> = data.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        self.accessor(json!({ "bufferView": view, "componentType": 5126, "count": data.len(), "type": "VEC2" }))
    }

    fn color(&mut self, data: &[[u8; 4]]) -> usize {
        let view = self.view(data.as_flattened(), Some(ARRAY_BUFFER));
        self.accessor(json!({ "bufferView": view, "componentType": 5121, "normalized": true, "count": data.len(), "type": "VEC4" }))
    }

    fn indices(&mut self, data: &[u32]) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|i| i.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ELEMENT_BUFFER));
        self.accessor(json!({ "bufferView": view, "componentType": 5125, "count": data.len(), "type": "SCALAR" }))
    }

    /// A displacement stored only where it is not zero.
    fn sparse(&mut self, data: &[Vec3], bounds: bool) -> usize {
        let used: Vec<usize> = (0..data.len()).filter(|i| data[*i].length_squared() > 1e-14).collect();
        let mut a = json!({ "componentType": 5126, "count": data.len(), "type": "VEC3" });
        if bounds {
            let (lo, hi) = bounds_of(data);
            a["min"] = json!(lo.to_array());
            a["max"] = json!(hi.to_array());
        }
        if !used.is_empty() {
            let index: Vec<u8> = used.iter().flat_map(|i| (*i as u32).to_le_bytes()).collect();
            let value: Vec<u8> = used.iter().flat_map(|i| data[*i].to_array()).flat_map(f32::to_le_bytes).collect();
            let (index, value) = (self.view(&index, None), self.view(&value, None));
            a["sparse"] = json!({
                "count": used.len(),
                "indices": { "bufferView": index, "componentType": 5125 },
                "values": { "bufferView": value },
            });
        }
        self.accessor(a)
    }

    fn texture(&mut self, image: &RgbImage) -> Result<usize> {
        let mut png = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .map_err(|e| Error::Invalid(format!("texture encoding failed: {e}")))?;
        let view = self.view(&png, None);
        self.images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
        self.textures.push(json!({ "source": self.images.len() - 1, "sampler": 0 }));
        Ok(self.textures.len() - 1)
    }

    fn material(&mut self, value: Value) -> usize {
        self.materials.push(value);
        self.materials.len() - 1
    }

    fn mesh(&mut self, name: &str, primitives: Vec<Value>, weights: Option<(&[f32], &[String])>) {
        let mut mesh = json!({ "name": name, "primitives": primitives });
        if let Some((weights, names)) = weights {
            mesh["weights"] = json!(weights);
            mesh["extras"] = json!({ "targetNames": names });
        }
        self.meshes.push(mesh);
        self.nodes.push(json!({ "name": name, "mesh": self.meshes.len() - 1 }));
    }

    fn finish(mut self, title: &str) -> Vec<u8> {
        self.body.resize(self.body.len().next_multiple_of(4), 0);
        let mut root = json!({
            "asset": { "version": "2.0", "generator": concat!("DayDream ", env!("CARGO_PKG_VERSION")) },
            "scene": 0,
            "scenes": [{ "name": title, "nodes": (0..self.nodes.len()).collect::<Vec<_>>() }],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "materials": self.materials,
            "accessors": self.accessors,
            "bufferViews": self.views,
            "buffers": [{ "byteLength": self.body.len() }],
            "samplers": [{ "magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497 }],
        });
        if !self.images.is_empty() {
            root["images"] = self.images.into();
            root["textures"] = self.textures.into();
        }
        let mut text = root.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let total = 12 + 8 + text.len() + 8 + self.body.len();
        let mut out = Vec::with_capacity(total);
        out.extend(b"glTF");
        for word in [2, total as u32, text.len() as u32, 0x4E4F_534A] {
            out.extend(word.to_le_bytes());
        }
        out.extend(text);
        for word in [self.body.len() as u32, 0x004E_4942] {
            out.extend(word.to_le_bytes());
        }
        out.extend(self.body);
        out
    }
}

fn bounds_of(data: &[Vec3]) -> (Vec3, Vec3) {
    data.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
}

/// Blend model vertices into the vertices that are drawn.
fn expand(model: &Model, q: &[Vec3]) -> Vec<Vec3> {
    let r = &model.render;
    r.a.iter().zip(&r.b).zip(&r.t).map(|((a, b), t)| q[*a as usize].lerp(q[*b as usize], *t)).collect()
}

/// The subset of render vertices one mesh uses, with remapped indices.
struct Subset {
    vertices: Vec<usize>,
    indices: Vec<Vec<u32>>,
}

fn subset(count: usize, lists: &[&[[u16; 3]]]) -> Subset {
    let mut map = vec![u32::MAX; count];
    let mut vertices = Vec::new();
    let indices = lists
        .iter()
        .map(|list| {
            list.iter()
                .flatten()
                .map(|v| {
                    let slot = &mut map[*v as usize];
                    if *slot == u32::MAX {
                        *slot = vertices.len() as u32;
                        vertices.push(*v as usize);
                    }
                    *slot
                })
                .collect()
        })
        .collect();
    Subset { vertices, indices }
}

pub fn glb(model: &Model, doc: &Document, options: Options) -> Result<Vec<u8>> {
    if ![512, 1024, 2048, 4096].contains(&options.texture_size) {
        return Err(Error::Invalid("texture size must be 512, 1024, 2048 or 4096".into()));
    }
    let mut eval = Evaluator::default();
    eval.update(model, doc);
    let mut w = Writer::default();
    let look = &doc.appearance;

    // Expression weights stay editable as morph targets when requested;
    // otherwise the pose is baked into the positions.
    let mut base = if options.morphs { eval.rest.clone() } else { eval.posed.clone() };
    for (t, part) in model.triangles.iter().zip(&model.triangle_part) {
        if PART_EYE.contains(part) || PART_CORNEA.contains(part) {
            t.iter().for_each(|v| base[*v as usize] = eval.posed[*v as usize]);
        }
    }
    let mut normals = Vec::new();
    vertex_normals(&base, &model.triangles, &mut normals);
    let positions = expand(model, &base);
    let render_normals: Vec<Vec3> = expand(model, &normals).into_iter().map(|n| n.normalize_or(Vec3::Z)).collect();

    let names: Vec<usize> = if options.morphs { (0..model.expression_names.len()).collect() } else { Vec::new() };
    let morphs: Vec<(Vec<Vec3>, Vec<Vec3>)> = names
        .par_iter()
        .map(|k| {
            let mut moved = base.clone();
            for (v, d) in model.expressions.shape(*k) {
                moved[v] += d;
            }
            let mut n = Vec::new();
            vertex_normals(&moved, &model.triangles, &mut n);
            let delta = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(a, b)| *a - *b).collect::<Vec<_>>();
            (expand(model, &delta(&moved, &base)), expand(model, &delta(&n, &normals)))
        })
        .collect();
    let weights: Vec<f32> = names.iter().map(|k| eval.weights[*k]).collect();
    let labels: Vec<String> = names.iter().map(|k| model.expression_names[*k].clone()).collect();

    let config = &model.configurations[doc.configuration as usize];
    let skin_size = options.texture_size;
    let (skin, bust) = rayon::join(
        || bake_skin(&model.directory, "skin", look, skin_size),
        || bake_skin(&model.directory, "bust", look, skin_size.min(1024) / 2),
    );
    let mut lists: Vec<(&[[u16; 3]], usize)> = Vec::new();
    for (name, maps, list) in [("Skin", skin?, &config.skin), ("Bust", bust?, &config.bust)] {
        if !list.is_empty() {
            let (color, normal, rough) = (w.texture(&maps.color)?, w.texture(&maps.normal)?, w.texture(&maps.surface)?);
            let material = w.material(json!({
                "name": name,
                "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": color },
                    "metallicRoughnessTexture": { "index": rough },
                    "metallicFactor": 0.0,
                },
                "normalTexture": { "index": normal, "scale": look.skin_detail },
                "occlusionTexture": { "index": rough },
            }));
            lists.push((list, material));
        }
    }
    let shade = |c: [f32; 3], rough: f32| json!({ "baseColorFactor": [c[0], c[1], c[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": rough });
    let cap_material = w.material(json!({ "name": "Cut", "pbrMetallicRoughness": shade([0.05, 0.05, 0.055], 0.85) }));
    lists.push((&config.cap, cap_material));

    let part = |w: &mut Writer, name: &str, lists: &[(&[[u16; 3]], usize)], uv: &[[f32; 2]], color: Option<&[[u8; 4]]>, morph: bool| {
        let s = subset(positions.len(), &lists.iter().map(|l| l.0).collect::<Vec<_>>());
        let gather = |q: &[Vec3]| s.vertices.iter().map(|v| q[*v]).collect::<Vec<_>>();
        let mut attributes = json!({
            "POSITION": w.vec3(&gather(&positions), true),
            "NORMAL": w.vec3(&gather(&render_normals), false),
            "TEXCOORD_0": w.vec2(&s.vertices.iter().map(|v| uv[*v]).collect::<Vec<_>>()),
        });
        if let Some(c) = color {
            attributes["COLOR_0"] = w.color(&s.vertices.iter().map(|v| c[*v]).collect::<Vec<_>>()).into();
        }
        let targets: Vec<Value> = if morph {
            morphs.iter().map(|(p, n)| json!({ "POSITION": w.sparse(&gather(p), true), "NORMAL": w.sparse(&gather(n), false) })).collect()
        } else {
            Vec::new()
        };
        let primitives = lists
            .iter()
            .zip(&s.indices)
            .map(|((_, material), index)| {
                let mut p = json!({ "attributes": attributes, "indices": w.indices(index), "material": material });
                if !targets.is_empty() {
                    p["targets"] = json!(targets);
                }
                p
            })
            .collect();
        w.mesh(name, primitives, (!targets.is_empty()).then_some((&weights, &labels)));
    };

    // glTF puts the texture origin at the top left.
    let uv: Vec<[f32; 2]> = model.render.uv.iter().map(|t| [t[0], 1.0 - t[1]]).collect();
    part(&mut w, "Head", &lists, &uv, None, options.morphs);

    let iris = w.texture(&bake_iris(&model.directory, look)?)?;
    let eye_material = w.material(json!({
        "name": "Eye",
        "pbrMetallicRoughness": { "baseColorTexture": { "index": iris }, "metallicFactor": 0.0, "roughnessFactor": 0.35 },
    }));
    let cornea = w.material(json!({
        "name": "Cornea",
        "alphaMode": "BLEND",
        "pbrMetallicRoughness": { "baseColorFactor": [1.0, 1.0, 1.0, 0.08], "metallicFactor": 0.0, "roughnessFactor": 0.03 },
    }));
    let eye_uv = iris_uv(model);
    for (k, side) in ["Left", "Right"].iter().enumerate() {
        part(&mut w, &format!("{side} Eye"), &[(&model.part_index[PART_EYE[k] as usize], eye_material)], &eye_uv, None, false);
        part(&mut w, &format!("{side} Cornea"), &[(&model.part_index[PART_CORNEA[k] as usize], cornea)], &uv, None, false);
    }

    let tint: Vec<[u8; 4]> = model.render.a.iter().map(|v| mouth_color(model.mouth_tint[*v as usize])).collect();
    let mouth = w.material(json!({ "name": "Mouth", "pbrMetallicRoughness": shade([1.0; 3], 0.28) }));
    let tongue = w.material(json!({ "name": "Tongue", "pbrMetallicRoughness": shade([0.38, 0.105, 0.095], 0.42) }));
    for (name, k, m, colors) in [
        ("Upper Teeth", PART_TEETH_UPPER, mouth, Some(tint.as_slice())),
        ("Lower Teeth", PART_TEETH_LOWER, mouth, Some(tint.as_slice())),
        ("Tongue", PART_TONGUE, tongue, None),
    ] {
        part(&mut w, name, &[(&model.part_index[k as usize], m)], &uv, colors, options.morphs);
    }

    if options.hair {
        let c = look.hair_color();
        let hair = w.material(json!({ "name": "Hair", "doubleSided": true, "pbrMetallicRoughness": shade(c, 0.45) }));
        let lash = w.material(json!({ "name": "Lashes", "doubleSided": true, "pbrMetallicRoughness": shade([0.008, 0.006, 0.005], 0.5) }));
        // Strands follow the exported pose; they carry no morph targets.
        for s in &model.strands {
            let wanted = match s.info.kind.as_str() {
                "lashes" => look.lash_length > 0.0,
                _ => s.info.id == format!("brow_{}", look.brow_style),
            };
            if wanted {
                let lines = rooted(s, &eval.posed, look);
                let material = if s.info.kind == "lashes" { lash } else { hair };
                ribbons(&mut w, &s.info.label, &lines, material);
            }
        }
        if let Some(style) = model.hairstyle(&look.hair_style) {
            ribbons(&mut w, &style.label, &carried(style, model, &eval.rest), hair);
        }
    }
    Ok(w.finish(&doc.name))
}

struct Line {
    points: Vec<Vec3>,
    outward: Vec3,
    width: f32,
}

fn rooted(s: &Strands, p: &[Vec3], look: &Appearance) -> Vec<Line> {
    let brows = s.info.kind != "lashes";
    let count = if brows { (s.root.len() as f32 * look.brow_density) as usize } else { s.root.len() };
    let scale = if brows { 1.0 } else { look.lash_length };
    (0..count)
        .map(|k| {
            let ids = s.root[k].map(usize::from);
            let root = (0..3).map(|i| p[ids[i]] * s.bary[k][i]).sum::<Vec3>();
            let frame = root_frame(ids.map(|i| p[i]));
            let offsets = &s.offset[k * s.info.points..(k + 1) * s.info.points];
            let points = offsets.iter().map(|o| root + frame * (Vec3::from(*o) * scale)).collect();
            Line { points, outward: frame.z_axis, width: s.width[k] }
        })
        .collect()
}

/// The frame of `tools/assets/strands.py`: first edge, bitangent, normal.
pub fn root_frame(t: [Vec3; 3]) -> Mat3 {
    let x = (t[1] - t[0]).normalize_or(Vec3::X);
    let n = x.cross(t[2] - t[0]).normalize_or(Vec3::Z);
    Mat3::from_cols(x, n.cross(x), n)
}

fn carried(style: &Hairstyle, model: &Model, rest: &[Vec3]) -> Vec<Line> {
    let moved: Vec<Vec3> = style.control_vertex.iter().map(|v| rest[*v as usize] - model.positions[*v as usize]).collect();
    let per = style.points_per_strand;
    style
        .points
        .chunks_exact(per)
        .enumerate()
        .map(|(k, points)| {
            let blend = |from: usize| {
                (from..from + 4).map(|i| moved[style.control[k][i] as usize] * (style.weight[k][i] as f32 / 255.0)).sum::<Vec3>()
            };
            let (root, tip) = (blend(0), blend(4));
            let points: Vec<Vec3> = points.iter().enumerate().map(|(i, p)| *p + root.lerp(tip, i as f32 / (per - 1) as f32)).collect();
            let outward = (points[0] - Vec3::new(0.0, 0.315, 0.010)).normalize_or(Vec3::Y);
            Line { points, outward, width: style.width[k] }
        })
        .collect()
}

/// Flat ribbons facing away from the head.
fn ribbons(w: &mut Writer, name: &str, lines: &[Line], material: usize) {
    let (mut p, mut n, mut index) = (Vec::new(), Vec::new(), Vec::new());
    for line in lines {
        let count = line.points.len();
        for (i, q) in line.points.iter().enumerate() {
            let along = line.points[(i + 1).min(count - 1)] - line.points[i.saturating_sub(1)];
            let side = along.cross(line.outward).normalize_or(Vec3::X);
            let taper = 1.0 - (i as f32 / (count - 1) as f32).powi(3);
            // Exported strands are wider than drawn ones, which are smoothed
            // by the viewport.
            let half = side * line.width * 1.6 * taper.max(0.08);
            if i + 1 < count {
                let v = p.len() as u32;
                index.extend([v, v + 2, v + 1, v + 1, v + 2, v + 3]);
            }
            p.extend([*q - half, *q + half]);
            let normal = side.cross(along).normalize_or(line.outward);
            n.extend([normal, normal]);
        }
    }
    if p.is_empty() {
        return;
    }
    let attributes = json!({ "POSITION": w.vec3(&p, true), "NORMAL": w.vec3(&n, false) });
    let primitive = json!({ "attributes": attributes, "indices": w.indices(&index), "material": material });
    w.mesh(name, vec![primitive], None);
}

pub fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

struct SkinMaps {
    color: RgbImage,
    normal: RgbImage,
    surface: RgbImage,
}

fn load_map(directory: &Path, name: &str, size: Option<u32>) -> Result<RgbImage> {
    let path = directory.join(format!("{name}.png"));
    let image = image::open(&path).map_err(|e| Error::Asset(path.display().to_string(), e.to_string()))?.into_rgb8();
    Ok(match size {
        Some(size) if size != image.width() => imageops::resize(&image, size, size, imageops::FilterType::Triangle),
        _ => image,
    })
}

fn bake_skin(directory: &Path, name: &str, look: &Appearance, size: u32) -> Result<SkinMaps> {
    let tissue = load_map(directory, &format!("{name}_tissue"), Some(size))?;
    let surface = load_map(directory, &format!("{name}_surface"), Some(size))?;
    let normal = load_map(directory, &format!("{name}_normal"), Some(size))?;
    let mut color = RgbImage::new(size, size);
    let mut orm = RgbImage::new(size, size);
    let row = size as usize * 3;
    color.par_chunks_mut(row).zip(orm.par_chunks_mut(row)).enumerate().for_each(|(y, (color, orm))| {
        for x in 0..size as usize {
            let t = tissue.get_pixel(x as u32, y as u32).0.map(|v| v as f32 / 255.0);
            let s = surface.get_pixel(x as u32, y as u32).0.map(|v| v as f32 / 255.0);
            let c = look.skin_color(Tissue { blood: t[0], melanin: t[1], lips: t[2], freckle: s[2] });
            color[x * 3..x * 3 + 3].copy_from_slice(&c.map(to_srgb));
            orm[x * 3..x * 3 + 3].copy_from_slice(&[(s[1] * 255.0) as u8, (look.skin_roughness(s[0]) * 255.0) as u8, 0]);
        }
    });
    Ok(SkinMaps { color, normal, surface: orm })
}

/// Iris coordinates: the texture spans `IRIS_SPAN` eye radii around the pupil
/// axis of each eye.
const IRIS_SPAN: f32 = 1.05;
/// Limbus radius as a share of the eye radius.
pub const LIMBUS: f32 = 0.405;

fn iris_uv(model: &Model) -> Vec<[f32; 2]> {
    let r = &model.render;
    r.a.iter()
        .map(|v| {
            let p = model.positions[*v as usize];
            let c = model.eye_center[usize::from(p.x < 0.0)];
            let d = (p - c) / (crate::evaluate::TEMPLATE_EYE_RADIUS * IRIS_SPAN);
            [0.5 + 0.5 * d.x, 0.5 - 0.5 * d.y]
        })
        .collect()
}

fn bake_iris(directory: &Path, look: &Appearance) -> Result<RgbImage> {
    let map = load_map(directory, "iris", None)?;
    let (outer, inner) = look.iris_color();
    let size = 1024u32;
    let pupil = 0.24 + 0.34 * look.pupil_size;
    let mut out = RgbImage::new(size, size);
    out.par_chunks_mut(size as usize * 3).enumerate().for_each(|(y, row)| {
        for x in 0..size as usize {
            let at = |v: usize| (v as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let (dx, dy) = (at(x) * IRIS_SPAN, at(y) * IRIS_SPAN);
            let r = dx.hypot(dy) / LIMBUS;
            let angle = dy.atan2(dx) / std::f32::consts::TAU + 0.5;
            let u = ((angle * map.width() as f32) as u32).min(map.width() - 1);
            let sample = |radial: f32| {
                let v = (radial.clamp(0.0, 1.0) * (map.height() - 1) as f32) as u32;
                map.get_pixel(u, v).0.map(|c| c as f32 / 255.0)
            };
            let m = sample((r - pupil) / (1.0 - pupil));
            let red = 0.10 + look.sclera_redness * (0.22 * smooth(1.0, 2.2, r) + 0.9 * sample((r - 1.0) / 1.4)[2]);
            let sclera = [0.78, 0.78 * (1.0 - red * 0.55), 0.78 * (1.0 - red * 0.60)];
            let ring = 1.0 - 0.75 * smooth(0.78, 1.0, r);
            let c: [f32; 3] = std::array::from_fn(|i| {
                let stroma = (inner[i] + (outer[i] - inner[i]) * m[1]) * (0.35 + 1.45 * m[0]) * ring;
                let lit = stroma * smooth(pupil - 0.03, pupil + 0.03, r);
                lit + (sclera[i] - lit) * smooth(0.94, 1.08, r)
            });
            row[x * 3..x * 3 + 3].copy_from_slice(&c.map(to_srgb));
        }
    });
    Ok(out)
}

/// Enamel or gum color, darker towards the throat. Linear, as glTF expects.
fn mouth_color([enamel, front]: [u8; 2]) -> [u8; 4] {
    let (e, f) = (enamel as f32 / 255.0, front as f32 / 255.0);
    let c: [u8; 3] = std::array::from_fn(|i| {
        let gum = [0.42, 0.13, 0.12][i];
        let tooth = [0.72, 0.66, 0.54][i];
        ((gum + (tooth - gum) * e) * (0.35 + 0.65 * f) * 255.0) as u8
    });
    [c[0], c[1], c[2], 255]
}

/// PNG bytes from tightly packed RGB pixels.
pub fn encode_png(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>> {
    let expected = width as usize * height as usize * 3;
    if rgb.len() != expected || expected == 0 {
        return Err(Error::Invalid(format!("expected {expected} bytes of pixels, got {}", rgb.len())));
    }
    let image = image::ImageBuffer::<Rgb<u8>, _>::from_raw(width, height, rgb).expect("length was checked");
    let mut out = Vec::new();
    image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(out)
}
