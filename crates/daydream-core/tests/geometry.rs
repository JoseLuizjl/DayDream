mod common;

use common::*;
use daydream_core::model::PART_BUST;
use glam::Vec3;
use serde_json::json;

#[test]
fn model_is_symmetric_and_closed() {
    let m = model();
    // The scanned teeth are naturally uneven; edits only mirror across skin.
    let skin = (0..m.triangles.len()).filter(|t| m.is_skin(*t)).flat_map(|t| m.triangles[t].map(usize::from));
    let worst = skin
        .map(|v| (m.positions[v] * Vec3::new(-1.0, 1.0, 1.0)).distance(m.positions[m.mirror[v] as usize]))
        .fold(0.0, f32::max);
    assert!(worst < 2e-3, "asymmetry {worst}");
    for (k, c) in m.configurations.iter().enumerate() {
        let mut edges = std::collections::HashMap::new();
        let weld = |i: u16| {
            let r = &m.render;
            let (a, b, t) = (r.a[i as usize], r.b[i as usize], (r.t[i as usize] * 1e4) as u32);
            if t == 0 { (a, a, 0) } else if a < b { (a, b, t) } else { (b, a, 10_000 - t) }
        };
        for t in c.skin.iter().chain(&c.bust).chain(&c.cap) {
            for e in 0..3 {
                let (a, b) = (weld(t[e]), weld(t[(e + 1) % 3]));
                if a != b {
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
        }
        let open = edges.values().filter(|n| **n == 1).count();
        assert_eq!(open, 0, "configuration {k} has {open} open edges");
    }
}

#[test]
fn every_preset_is_anatomically_sound() {
    let mut s = session();
    let ids: Vec<String> = model().presets.iter().map(|p| p.id.clone()).collect();
    assert!(ids.len() >= 8);
    let mut shapes: Vec<Vec<Vec3>> = Vec::new();
    for id in &ids {
        run(&mut s, json!({ "type": "new_character", "preset": id }));
        let e = s.evaluated();
        assert!(e.rest.iter().all(|p| p.is_finite()));
        let span = e.eyes[0].center.distance(e.eyes[1].center);
        assert!((0.052..0.074).contains(&span), "{id}: eye distance {span}");
        let height = handle(&s, "forehead").y - handle(&s, "chin").y;
        assert!((0.09..0.18).contains(&height), "{id}: face height {height}");
        for other in &shapes {
            assert!(reach(other, &e.rest) > 2.0, "{id} looks like another preset");
        }
        shapes.push(e.rest.clone());
    }
}

#[test]
fn sparse_packets_rebuild_the_full_geometry() {
    let mut s = session();
    let words = |b: &[u8]| b.chunks_exact(4).map(|c| c.try_into().unwrap()).collect::<Vec<[u8; 4]>>();
    let first = words(&s.geometry(false));
    let n = u32::from_le_bytes(first[2]) as usize;
    assert_eq!(u32::from_le_bytes(first[1]), 0);
    assert_eq!(first.len(), 12 + n * 6);
    let mut mirror: Vec<f32> = first[12..].iter().map(|w| f32::from_le_bytes(*w)).collect();

    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "inflate", "radius": 12, "strength": 1, "at": { "handle": "chin" } }] }));
    let next = words(&s.geometry(false));
    let count = u32::from_le_bytes(next[2]) as usize;
    assert_eq!(u32::from_le_bytes(next[1]), 1);
    assert!(count < n / 10, "a small stroke sends {count} vertices");
    let index: Vec<usize> = next[12..12 + count].iter().map(|w| u32::from_le_bytes(*w) as usize).collect();
    let values: Vec<f32> = next[12 + count..].iter().map(|w| f32::from_le_bytes(*w)).collect();
    for (k, v) in index.iter().enumerate() {
        for c in 0..3 {
            mirror[v * 3 + c] = values[k * 3 + c];
            mirror[(n + v) * 3 + c] = values[(count + k) * 3 + c];
        }
    }
    let full = words(&s.geometry(true));
    for (a, b) in mirror.iter().zip(full[12..].iter().map(|w| f32::from_le_bytes(*w))) {
        assert!((a - b).abs() < 1e-4);
    }
}

#[test]
fn shoulders_follow_the_neck() {
    let mut s = session();
    average(&mut s);
    let m = model();
    let before = s.evaluated().rest.clone();
    run(&mut s, json!({ "type": "set_parameters", "values": { "neck_width": 1.0 } }));
    let bust = m.triangles.iter().zip(&m.triangle_part).filter(|(_, p)| **p == PART_BUST).flat_map(|(t, _)| t.map(usize::from));
    assert!(bust.map(|v| before[v].distance(s.evaluated().rest[v])).fold(0.0, f32::max) > 1e-3);
}

/// Prints the cost of the interactive paths; run with `--nocapture`.
#[test]
fn interactive_edits_are_fast() {
    let mut s = session();
    let mut time = |name: &str, f: &mut dyn FnMut(&mut daydream_core::Session, usize)| {
        let mut ms: Vec<f64> = (0..30)
            .map(|k| {
                let t = std::time::Instant::now();
                f(&mut s, k);
                s.geometry(false);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!("{name}: best {:.2} ms, median {:.2} ms, p90 {:.2} ms", ms[0], ms[15], ms[27]);
        ms[15]
    };
    let slider = time("parameter", &mut |s, k| run(s, json!({ "type": "set_parameters", "values": { "nose_width": k as f32 / 40.0 } })));
    let stroke = time("sculpt dab", &mut |s, _| run(s, json!({ "type": "sculpt", "strokes": [{ "tool": "smooth", "radius": 20, "strength": 0.5, "repeat": 1, "at": { "handle": "cheek_l" } }] })));
    let pose = time("pose solve", &mut |s, k| run(s, json!({ "type": "move_handles", "target": "expression", "moves": [{ "handle": "mouth_corner_l", "displacement": [0, (k % 5) as f32, 0] }] })));
    // Generous bounds: shared machines are noisy.
    assert!(slider < 60.0 && stroke < 80.0 && pose < 60.0);
}
