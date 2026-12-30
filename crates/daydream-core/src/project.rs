//! Project files: a zip holding the document as JSON, and the sculpt and hair
//! guides as binary.
//!
//! Format 1 described hair by name inside the appearance. Such files open with
//! the hairstyle of that name.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::document::Document;
use crate::error::{Error, Result, check_range};
use crate::expression::{GAZE_PITCH, GAZE_YAW, is_gaze_shape};
use crate::groom::styles::Choice;
use crate::groom::{Groom, Guides, MAX_GUIDE_POINTS, MAX_GUIDES, PAINTS};
use crate::model::Model;
use crate::view::View;

pub const EXTENSION: &str = "daydream";
const FORMAT: u32 = 2;
const MAX_ENTRY: u64 = 32 << 20;
/// Preset faces reach 11; anything far beyond is a damaged file.
const MAX_COMPONENT: f32 = 16.0;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    app_version: String,
    /// Vertex count of the head model the sculpt belongs to.
    vertices: usize,
    document: Document,
    view: View,
}

pub fn encode(model: &Model, doc: &Document, view: &View, thumbnail: Option<&[u8]>) -> Result<Vec<u8>> {
    let manifest = Manifest {
        format: FORMAT,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        vertices: model.vertex_count(),
        document: doc.clone(),
        view: view.clone(),
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| Error::Project(e.to_string()))?;
    let mut sculpt = Vec::new();
    for (v, d) in doc.sculpt.delta.iter().enumerate().filter(|(_, d)| **d != Vec3::ZERO) {
        sculpt.extend((v as u32).to_le_bytes());
        d.to_array().iter().for_each(|f| sculpt.extend(f.to_le_bytes()));
    }
    let mut hair = Vec::new();
    doc.hair.groups.iter().for_each(|g| write_guides(&g.guides, &mut hair));
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let fail = |e: zip::result::ZipError| Error::Project(e.to_string());
    let options = SimpleFileOptions::default();
    let entries =
        [("project.json", Some(json.as_slice())), ("sculpt.bin", Some(&sculpt)), ("hair.bin", Some(&hair)), ("thumbnail.png", thumbnail)];
    for (name, data) in entries {
        if let Some(data) = data {
            zip.start_file(name, options).map_err(fail)?;
            zip.write_all(data)?;
        }
    }
    Ok(zip.finish().map_err(fail)?.into_inner())
}

pub fn decode(model: &Model, bytes: &[u8]) -> Result<(Document, View)> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| Error::Project(e.to_string()))?;
    let mut entry = |name: &str| -> Result<Vec<u8>> {
        let file = zip.by_name(name).map_err(|e| Error::Project(format!("{name}: {e}")))?;
        let mut out = Vec::new();
        file.take(MAX_ENTRY + 1).read_to_end(&mut out)?;
        if out.len() as u64 > MAX_ENTRY {
            return Err(Error::Project(format!("{name} is too large")));
        }
        Ok(out)
    };
    let bad = |e: serde_json::Error| Error::Project(e.to_string());
    let mut json: serde_json::Value = serde_json::from_slice(&entry("project.json")?).map_err(bad)?;
    let format = json["format"].as_u64().unwrap_or(0);
    let old_hair = match format {
        1 => {
            let look = json["document"]["appearance"].as_object_mut();
            let look = look.ok_or_else(|| Error::Project("the appearance is missing".into()))?;
            Some(Choice::take(look).map_err(bad)?)
        }
        2 => None,
        _ => {
            return Err(Error::Project(format!("format {format} is not supported by this version")));
        }
    };
    let manifest: Manifest = serde_json::from_value(json).map_err(bad)?;
    if manifest.vertices != model.vertex_count() {
        return Err(Error::Project("the project was made with a different head model".into()));
    }
    let mut delta = vec![Vec3::ZERO; model.vertex_count()];
    let sculpt = entry("sculpt.bin")?;
    if sculpt.len() % 16 != 0 {
        return Err(Error::Project("sculpt data is truncated".into()));
    }
    for row in sculpt.chunks_exact(16) {
        let word = |k: usize| <[u8; 4]>::try_from(&row[k * 4..k * 4 + 4]).expect("four bytes");
        let v = u32::from_le_bytes(word(0)) as usize;
        let d = Vec3::new(f32::from_le_bytes(word(1)), f32::from_le_bytes(word(2)), f32::from_le_bytes(word(3)));
        match delta.get_mut(v) {
            Some(slot) if d.is_finite() && d.length() < 0.1 => *slot = d,
            _ => return Err(Error::Project("sculpt data is out of range".into())),
        }
    }
    let mut doc = manifest.document;
    doc.sculpt.delta = Arc::new(delta);
    match old_hair {
        Some(choice) => doc.hair = Groom { groups: choice.groups(model)? },
        None => {
            let bytes = entry("hair.bin")?;
            let mut rest = bytes.as_slice();
            for g in &mut doc.hair.groups {
                g.guides = Arc::new(read_guides(&mut rest)?);
            }
            if !rest.is_empty() {
                return Err(Error::Project("hair data does not match its groups".into()));
            }
        }
    }
    validate(model, &doc)?;
    manifest.view.validate()?;
    Ok((doc, manifest.view))
}

fn validate(model: &Model, doc: &Document) -> Result<()> {
    let id = &doc.identity;
    if id.components.len() != model.identity_names.len() || !id.components.iter().all(|c| c.is_finite() && c.abs() <= MAX_COMPONENT) {
        return Err(Error::Project("identity components are invalid".into()));
    }
    for (name, v) in &id.parameters {
        model.parameter(name)?;
        v.iter().try_for_each(|v| check_range(name, *v, -1.0, 1.0).map(drop))?;
    }
    for (name, d) in &id.handles {
        let max = model.handles[model.handle(name)?].info.limit * 1.001;
        check_range(name, d.length(), 0.0, max)?;
    }
    for (name, w) in &doc.expression.weights {
        if model.expression(name).is_none() || is_gaze_shape(name) {
            return Err(Error::Project(format!("unknown expression {name}")));
        }
        check_range(name, *w, 0.0, 1.0)?;
    }
    check_range("gaze yaw", doc.expression.gaze[0], -GAZE_YAW, GAZE_YAW)?;
    check_range("gaze pitch", doc.expression.gaze[1], -GAZE_PITCH, GAZE_PITCH)?;
    check_range("sculpt strength", doc.sculpt.strength, 0.0, 1.0)?;
    doc.appearance.validate(model)?;
    doc.hair.validate(model)
}

/// `[guides u32, points per guide u32]`, then roots (u16), their barycentric
/// coordinates, points and brushed multipliers (f32), little endian.
fn write_guides(g: &Guides, out: &mut Vec<u8>) {
    [g.count() as u32, g.per as u32].iter().for_each(|w| out.extend(w.to_le_bytes()));
    g.root.iter().flatten().for_each(|v| out.extend(v.to_le_bytes()));
    let floats =
        g.bary.iter().flatten().copied().chain(g.points.iter().flat_map(|p| p.to_array())).chain(g.paint.iter().flatten().copied());
    floats.for_each(|f| out.extend(f.to_le_bytes()));
}

fn read_guides(from: &mut &[u8]) -> Result<Guides> {
    let mut take = |bytes: usize| from.split_off(..bytes).ok_or_else(|| Error::Project("hair data is truncated".into()));
    let head = take(8)?;
    let word = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four bytes")) as usize;
    let (count, per) = (word(&head[..4]), word(&head[4..]));
    if count > MAX_GUIDES || per > MAX_GUIDE_POINTS {
        return Err(Error::Project("hair data is out of range".into()));
    }
    let root = take(count * 6)?.chunks_exact(6).map(|c| [0, 2, 4].map(|i| u16::from_le_bytes([c[i], c[i + 1]]))).collect();
    let mut floats = |n: usize| -> Result<Vec<f32>> {
        Ok(take(n * 4)?.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().expect("four bytes"))).collect())
    };
    let rows = |f: Vec<f32>| f.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>();
    let bary = rows(floats(count * 3)?);
    let points = rows(floats(count * per * 3)?).into_iter().map(Vec3::from).collect();
    let paint = floats(count * PAINTS)?.chunks_exact(PAINTS).map(|c| c.try_into().expect("one value per slot")).collect();
    Ok(Guides { per, root, bary, points, paint })
}

/// Write through a temporary file so a crash never leaves half a project.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = Path::new(&tmp);
    let mut file = fs::File::create(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    Ok(())
}
