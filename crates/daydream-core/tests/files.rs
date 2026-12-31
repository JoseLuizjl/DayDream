mod common;

use common::*;
use daydream_core::export::{self, Options};
use daydream_core::view::{Focus, ViewPatch};
use daydream_core::{Error, project};
use serde_json::{Value, json};

fn customized() -> daydream_core::Session {
    let mut s = session();
    run(&mut s, json!({ "type": "new_character", "preset": "saoirse", "configuration": "head_neck", "name": "Test" }));
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_width": -0.4 } }));
    run(&mut s, json!({ "type": "move_handles", "moves": [{ "handle": "chin", "displacement": [1, -2, 0] }] }));
    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "inflate", "radius": 20, "strength": 0.7, "at": { "handle": "cheek_r" } }] }));
    run(&mut s, json!({ "type": "apply_expression_preset", "preset": "smirk" }));
    run(&mut s, json!({ "type": "set_gaze", "yaw": -12, "pitch": 4 }));
    run(&mut s, json!({ "type": "set_appearance", "changes": { "freckles": 0.9, "eye_color": "blue" } }));
    s
}

#[test]
fn projects_round_trip() {
    let mut s = customized();
    s.set_view(&ViewPatch { focus: Some(Focus::Eyes), azimuth: Some(30.0), ..Default::default() }).unwrap();
    let bytes = project::encode(s.model(), s.document(), s.view(), Some(b"png")).unwrap();
    let (doc, view) = project::decode(s.model(), &bytes).unwrap();
    assert_eq!(&doc, s.document());
    assert_eq!(&view, s.view());

    let posed = s.evaluated().posed.clone();
    let mut other = session();
    other.open(doc, view).unwrap();
    assert_eq!(other.evaluated().posed, posed);
    assert!(!other.status().dirty);
}

#[test]
fn every_preset_can_be_reopened() {
    let mut s = session();
    let presets: Vec<_> = s.model().presets.iter().map(|p| p.id.clone()).collect();
    for preset in presets {
        run(&mut s, json!({ "type": "new_character", "preset": preset }));
        let bytes = project::encode(s.model(), s.document(), s.view(), None).unwrap();
        let (doc, _) = project::decode(s.model(), &bytes).unwrap_or_else(|e| panic!("{preset}: {e}"));
        assert_eq!(&doc, s.document());
    }
}

#[test]
fn damaged_projects_are_refused() {
    let s = customized();
    let good = project::encode(s.model(), s.document(), s.view(), None).unwrap();
    assert!(matches!(project::decode(s.model(), b"nonsense"), Err(Error::Project(_))));
    assert!(project::decode(s.model(), &good[..good.len() / 2]).is_err());
    let mut doc = s.document().clone();
    doc.identity.parameters.insert("nose_width".into(), [9.0, 9.0]);
    let bad = project::encode(s.model(), &doc, s.view(), None).unwrap();
    assert!(project::decode(s.model(), &bad).is_err());
}

#[test]
fn saving_replaces_the_file_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.daydream");
    project::write_atomic(&path, b"one").unwrap();
    project::write_atomic(&path, b"two").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"two");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

fn parse(glb: &[u8]) -> (Value, &[u8]) {
    let word = |at: usize| u32::from_le_bytes(glb[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(word(4), 2);
    assert_eq!(word(8), glb.len());
    let len = word(12);
    let root = serde_json::from_slice(&glb[20..20 + len]).unwrap();
    assert_eq!(word(20 + len), glb.len() - 28 - len);
    (root, &glb[28 + len..])
}

#[test]
fn glb_is_well_formed() {
    let s = customized();
    let glb = export::glb(s.model(), s.document(), Options { texture_size: 512, ..Default::default() }).unwrap();
    let (root, body) = parse(&glb);
    let list = |k: &str| root[k].as_array().unwrap().clone();
    let views = list("bufferViews");
    for v in &views {
        let end = v["byteOffset"].as_u64().unwrap() + v["byteLength"].as_u64().unwrap();
        assert!(end as usize <= body.len());
    }
    let accessors = list("accessors");
    for mesh in list("meshes") {
        for p in mesh["primitives"].as_array().unwrap() {
            let count = accessors[p["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"].as_u64().unwrap();
            let a = &accessors[p["indices"].as_u64().unwrap() as usize];
            let v = &views[a["bufferView"].as_u64().unwrap() as usize];
            let from = v["byteOffset"].as_u64().unwrap() as usize;
            let raw = &body[from..from + v["byteLength"].as_u64().unwrap() as usize];
            assert_eq!(raw.len() as u64, a["count"].as_u64().unwrap() * 4);
            assert!(raw.chunks_exact(4).all(|i| u64::from(u32::from_le_bytes(i.try_into().unwrap())) < count));
        }
    }
    let head = &list("meshes")[0];
    let names = head["extras"]["targetNames"].as_array().unwrap();
    assert_eq!(names.len(), s.model().expression_names.len());
    let at = names.iter().position(|n| n == "lip_corner_puller_l").unwrap();
    assert!((head["weights"][at].as_f64().unwrap() - 0.6).abs() < 1e-5);
    let names: Vec<_> = list("nodes").iter().map(|n| n["name"].as_str().unwrap().to_owned()).collect();
    for wanted in ["Head", "Left Eye", "Right Cornea", "Upper Teeth", "Tongue", "Hair", "Bun", "Brows", "Lashes"] {
        assert!(names.iter().any(|n| n == wanted), "{wanted} missing from {names:?}");
    }
}

#[test]
fn glb_can_bake_the_pose() {
    let s = customized();
    let glb = export::glb(s.model(), s.document(), Options { morphs: false, texture_size: 512, hair: false }).unwrap();
    let (root, _) = parse(&glb);
    assert!(root["meshes"][0]["primitives"][0].get("targets").is_none());
    assert!(export::glb(s.model(), s.document(), Options { texture_size: 333, ..Default::default() }).is_err());
}

/// Rewrite a project as an earlier version of the format.
fn as_format_1(s: &daydream_core::Session, look: Value) -> Vec<u8> {
    use std::io::{Read, Write};
    let new = project::encode(s.model(), s.document(), s.view(), None).unwrap();
    let mut from = zip::ZipArchive::new(std::io::Cursor::new(new)).unwrap();
    let mut text = String::new();
    from.by_name("project.json").unwrap().read_to_string(&mut text).unwrap();
    let mut json: Value = serde_json::from_str(&text).unwrap();
    json["format"] = 1.into();
    json["document"].as_object_mut().unwrap().remove("hair");
    json["view"].as_object_mut().unwrap().remove("hair");
    json["document"]["appearance"].as_object_mut().unwrap().extend(look.as_object().unwrap().clone());
    let mut sculpt = Vec::new();
    from.by_name("sculpt.bin").unwrap().read_to_end(&mut sculpt).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in [("project.json", json.to_string().into_bytes()), ("sculpt.bin", sculpt)] {
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn format_1_projects_open_with_their_hairstyle() {
    let s = customized();
    let look = json!({ "hair_style": "bob", "hair_melanin": 0.5, "hair_redness": 0.8, "hair_gray": 0.1, "brow_style": "full", "brow_density": 0.7, "lash_length": 1.2 });
    let (doc, _) = project::decode(s.model(), &as_format_1(&s, look)).unwrap();
    let styles: Vec<_> = doc.hair.groups.iter().map(|g| g.style.as_str()).collect();
    assert_eq!(styles, ["bob", "brow_full", "lashes"]);
    assert_eq!(doc.hair.groups[0].material.redness, 0.8);
    assert_eq!(doc.hair.groups[1].shape.density, 0.7);
    assert_eq!(doc.hair.groups[2].shape.length, 1.2);
    assert_eq!(doc.identity, s.document().identity);
    assert_eq!(doc.sculpt, s.document().sculpt);

    let bald = json!({ "hair_style": "none", "brow_style": "none", "lash_length": 0.0 });
    assert!(project::decode(s.model(), &as_format_1(&s, bald)).unwrap().0.hair.groups.is_empty());
}
