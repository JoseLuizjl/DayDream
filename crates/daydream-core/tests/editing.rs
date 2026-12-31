mod common;

use common::*;
use daydream_core::command::RigTarget;
use daydream_core::pick::Ray;
use daydream_core::sculpt::{Brush, Tool};
use daydream_core::{Error, Origin};
use glam::Vec3;
use serde_json::json;

fn ray_at(target: Vec3) -> Ray {
    Ray { origin: target + Vec3::Z * 0.6, direction: Vec3::NEG_Z }
}

fn brush(tool: Tool) -> Brush {
    Brush { tool, radius: 22.0, strength: 1.0, symmetric: true, hardness: 0.5 }
}

#[test]
fn layers_do_not_rewrite_each_other() {
    let mut s = session();
    let rest = s.evaluated().rest.clone();
    run(&mut s, json!({ "type": "apply_expression_preset", "preset": "laugh" }));
    assert_eq!(s.evaluated().rest, rest, "an expression must not change the identity");
    assert!(reach(&s.evaluated().posed, &rest) > 5.0);

    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "inflate", "radius": 25, "strength": 1, "at": { "handle": "cheek_l" } }] }));
    let smile = s.document().expression.clone();
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_width": 0.6 } }));
    assert_eq!(s.document().expression, smile);
    assert!(!s.document().sculpt.is_empty());

    run(&mut s, json!({ "type": "reset_expression" }));
    run(&mut s, json!({ "type": "reset_shape" }));
    run(&mut s, json!({ "type": "clear_sculpt" }));
    assert!(reach(&s.evaluated().rest, &rest) < 1e-3);
}

#[test]
fn configurations_keep_customizations() {
    let mut s = session();
    run(&mut s, json!({ "type": "set_parameters", "values": { "jaw_width": 0.5 } }));
    run(&mut s, json!({ "type": "move_handles", "moves": [{ "handle": "nose_tip", "displacement": [0, 2, 1] }] }));
    let before = s.document().clone();
    for c in ["head", "head_neck", "head_shoulders"] {
        run(&mut s, json!({ "type": "set_configuration", "configuration": c }));
    }
    assert_eq!(s.document(), &before);
}

#[test]
fn sided_parameters_move_one_side() {
    let mut s = session();
    average(&mut s);
    let m = model();
    let before = s.evaluated().rest.clone();
    let id = m.parameter_info.iter().find(|p| p.sided && p.group == "ears").unwrap().id.clone();
    run(&mut s, json!({ "type": "set_parameters", "values": { id: { "left": 1.0, "right": 0.0 } } }));
    let moved = |sign: f32| {
        (0..before.len()).filter(|v| m.positions[*v].x * sign > 0.02).map(|v| before[v].distance(s.evaluated().rest[v])).fold(0.0, f32::max)
    };
    assert!(moved(1.0) > 1e-3);
    assert!(moved(-1.0) < 1e-6);
}

#[test]
fn invalid_edits_change_nothing() {
    let mut s = session();
    let before = s.document().clone();
    for bad in [
        json!({ "type": "set_parameters", "values": { "nose_width": 1.5 } }),
        json!({ "type": "set_parameters", "values": { "no_such_parameter": 0.1 } }),
        json!({ "type": "set_expression", "weights": { "jaw_drop": -0.1 } }),
        json!({ "type": "set_expression", "weights": { "eyes_look_up_l": 0.5 } }),
        json!({ "type": "set_gaze", "yaw": 90, "pitch": 0 }),
        json!({ "type": "new_character", "preset": "nobody" }),
        json!({ "type": "set_appearance", "changes": { "hair_style": "mohawk" } }),
        json!({ "type": "set_appearance", "changes": { "skin_melanin": 2 } }),
        json!({ "type": "move_handles", "moves": [{ "handle": "chin", "displacement": [0, 900, 0] }] }),
        json!({ "type": "sculpt", "strokes": [{ "tool": "grab", "radius": 20, "strength": 1, "at": { "handle": "chin" } }] }),
        json!({ "type": "sculpt", "strokes": [{ "tool": "smooth", "radius": 500, "strength": 1, "at": { "handle": "chin" } }] }),
        json!({ "type": "sculpt", "strokes": [{ "tool": "smooth", "radius": 20, "strength": 1, "at": { "point": [0, 0, 900] } }] }),
        json!({ "type": "rename", "name": "  " }),
    ] {
        assert!(s.execute(&command(bad.clone()), Origin::Agent).is_err(), "{bad} should be rejected");
    }
    let good = command(json!({ "type": "set_parameters", "values": { "jaw_width": 0.4 } }));
    let bad = command(json!({ "type": "set_gaze", "yaw": 0, "pitch": 80 }));
    assert!(s.execute_all(&[good, bad], "Batch", Origin::Agent).is_err());
    assert_eq!(s.document(), &before);
    assert!(s.undo().unwrap().is_none(), "failed edits leave no history");
}

#[test]
fn undo_and_redo_restore_geometry() {
    let mut s = session();
    let start = s.evaluated().posed.clone();
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_length": 0.7 } }));
    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "grab", "radius": 25, "strength": 1, "at": { "handle": "cheek_l" }, "displacement": [4, 0, 6] }] }));
    run(&mut s, json!({ "type": "apply_expression_preset", "preset": "smile" }));
    let end = s.evaluated().posed.clone();
    for _ in 0..3 {
        assert!(s.undo().unwrap().is_some());
    }
    assert!(s.undo().unwrap().is_none());
    assert_eq!(s.evaluated().posed, start);
    for _ in 0..3 {
        assert!(s.redo().unwrap().is_some());
    }
    assert_eq!(s.evaluated().posed, end);
    s.undo().unwrap();
    run(&mut s, json!({ "type": "set_gaze", "yaw": 5, "pitch": 0 }));
    assert!(s.redo().unwrap().is_none(), "a new edit drops the redo branch");
}

#[test]
fn groups_are_one_step_and_exclude_other_clients() {
    let mut s = session();
    let before = s.document().clone();
    s.begin("Rework nose", Origin::Agent).unwrap();
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_width": 0.3 } }));
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_length": -0.3 } }));
    let other = command(json!({ "type": "set_gaze", "yaw": 1, "pitch": 1 }));
    assert!(matches!(s.execute(&other, Origin::Interface), Err(Error::Busy(_))));
    assert!(matches!(s.undo(), Err(Error::Busy(_))));
    s.commit(Origin::Agent).unwrap();
    assert_eq!(s.undo().unwrap().as_deref(), Some("Rework nose"));
    assert_eq!(s.document(), &before);

    s.begin("Discarded", Origin::Agent).unwrap();
    run(&mut s, json!({ "type": "set_parameters", "values": { "nose_width": 0.9 } }));
    s.cancel(Origin::Agent).unwrap();
    assert_eq!(s.document(), &before);
}

#[test]
fn grab_follows_the_pointer_and_stays_local() {
    let mut s = session();
    average(&mut s);
    let cheek = handle(&s, "cheek_l");
    let before = s.evaluated().posed.clone();
    let hit = s.begin_stroke(brush(Tool::Grab), ray_at(cheek)).unwrap().expect("the ray hits the cheek");
    s.move_stroke(ray_at(cheek + Vec3::new(0.004, 0.003, 0.0)), 1.0).unwrap();
    s.commit(Origin::Interface).unwrap();
    let after = &s.evaluated().posed;
    let moved = after[hit.vertex] - before[hit.vertex];
    assert!(moved.distance(Vec3::new(0.004, 0.003, 0.0)) < 0.0012, "moved {moved}");
    let twin = s.model().mirror[hit.vertex] as usize;
    let mirrored = after[twin] - before[twin];
    assert!((mirrored.x + moved.x).abs() < 2e-4 && (mirrored.y - moved.y).abs() < 2e-4);
    let far = handle(&s, "forehead");
    let v = s.model().handles[s.model().handle("forehead").unwrap()].vertex;
    assert_eq!(far, before[v]);
    assert_eq!(s.status().undo.as_deref(), Some("Grab"));
}

#[test]
fn dragging_one_lip_leaves_the_other() {
    let mut s = session();
    average(&mut s);
    let m = model();
    let before = s.evaluated().posed.clone();
    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "grab", "radius": 9, "strength": 1, "at": { "handle": "lip_upper_mid" }, "displacement": [0, 3, 0] }] }));
    let lower = m.region("lower_lip_region").unwrap();
    let most = (0..before.len()).filter(|v| m.region[*v] == lower).map(|v| before[v].distance(s.evaluated().posed[v])).fold(0.0, f32::max);
    assert!(most < 0.0010, "lower lip moved {most}");
}

#[test]
fn brushes_do_what_they_say() {
    let stroke = |tool: &str, strength: f32, repeat: u32| json!({ "type": "sculpt", "strokes": [{ "tool": tool, "radius": 22, "strength": strength, "repeat": repeat, "at": { "handle": "cheek_l" } }] });
    let mut s = session();
    average(&mut s);
    let v = s.model().handles[s.model().handle("cheek_l").unwrap()].vertex;
    let p0 = s.evaluated().posed.clone();
    let normal = s.evaluated().posed_normals(s.model())[v];

    run(&mut s, stroke("inflate", 1.0, 5));
    let out = (s.evaluated().posed[v] - p0[v]).dot(normal);
    assert!(out > 0.002, "inflate moved {out}");
    run(&mut s, stroke("restore", 1.0, 40));
    assert!(s.evaluated().posed[v].distance(p0[v]) < 1e-4);
    run(&mut s, json!({ "type": "clear_sculpt" }));

    let spread = |p: &[Vec3], ids: &[usize]| ids.iter().map(|i| p[*i].distance(p[v])).sum::<f32>();
    let ring: Vec<usize> = (0..p0.len()).filter(|i| p0[*i].distance(p0[v]) < 0.010 && s.model().sculpt_limit[*i] > 0.0).collect();
    run(&mut s, stroke("pinch", 1.0, 3));
    assert!(spread(&s.evaluated().posed, &ring) < 0.92 * spread(&p0, &ring));
    run(&mut s, json!({ "type": "clear_sculpt" }));

    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "grab", "radius": 5, "strength": 1, "at": { "handle": "cheek_l" }, "displacement": [0, 0, 6] }] }));
    let peak = s.document().sculpt.delta[v].length();
    run(&mut s, stroke("smooth", 1.0, 20));
    assert!(s.document().sculpt.delta[v].length() < 0.7 * peak);
}

#[test]
fn sculpt_stays_within_anatomical_limits() {
    let mut s = session();
    for _ in 0..12 {
        run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "grab", "radius": 40, "strength": 1, "at": { "handle": "nose_tip" }, "displacement": [0, 0, 90] }] }));
    }
    let m = model();
    for (d, max) in s.document().sculpt.delta.iter().zip(&m.sculpt_limit) {
        assert!(d.length() <= max * 1.0001);
    }
}

#[test]
fn sculpt_layer_can_be_hidden() {
    let mut s = session();
    let before = s.evaluated().rest.clone();
    run(&mut s, json!({ "type": "sculpt", "strokes": [{ "tool": "inflate", "radius": 30, "strength": 1, "at": { "handle": "chin" } }] }));
    let sculpted = s.evaluated().rest.clone();
    run(&mut s, json!({ "type": "set_sculpt_layer", "enabled": false }));
    assert!(reach(&s.evaluated().rest, &before) < 1e-3);
    let hidden = json!({ "type": "sculpt", "strokes": [{ "tool": "inflate", "radius": 30, "strength": 1, "at": { "handle": "chin" } }] });
    assert!(s.execute(&command(hidden), Origin::Agent).is_err());
    run(&mut s, json!({ "type": "set_sculpt_layer", "enabled": true }));
    assert_eq!(s.evaluated().rest, sculpted);
}

#[test]
fn handle_moves_shape_within_its_limit() {
    let mut s = session();
    average(&mut s);
    let (l, r) = (handle(&s, "jaw_angle_l"), handle(&s, "jaw_angle_r"));
    run(&mut s, json!({ "type": "move_handles", "symmetric": true, "moves": [{ "handle": "jaw_angle_l", "displacement": [3, -1, 0] }] }));
    let (dl, dr) = (handle(&s, "jaw_angle_l") - l, handle(&s, "jaw_angle_r") - r);
    assert!(dl.distance(Vec3::new(0.003, -0.001, 0.0)) < 3e-4, "{dl}");
    assert!(dr.distance(Vec3::new(-0.003, -0.001, 0.0)) < 3e-4, "{dr}");
    for _ in 0..10 {
        run(&mut s, json!({ "type": "move_handles", "moves": [{ "handle": "jaw_angle_l", "displacement": [50, 0, 0] }] }));
    }
    let info = &s.model().handles[s.model().handle("jaw_angle_l").unwrap()].info;
    assert!(s.document().identity.handles["jaw_angle_l"].length() <= info.limit * 1.0001);
}

#[test]
fn pose_drag_solves_for_the_expression() {
    let mut s = session();
    average(&mut s);
    let rest = s.evaluated().rest.clone();
    let from = handle(&s, "mouth_corner_l");
    s.begin_handle("mouth_corner_l", RigTarget::Expression, false).unwrap();
    let wanted = Vec3::new(0.004, 0.006, -0.002);
    s.move_handle(wanted).unwrap();
    s.commit(Origin::Interface).unwrap();
    let got = handle(&s, "mouth_corner_l") - from;
    assert!(got.distance(wanted) < 0.45 * wanted.length(), "wanted {wanted}, got {got}");
    let w = &s.document().expression.weights;
    assert!(w.get("lip_corner_puller_l").copied().unwrap_or(0.0) > 0.1, "{w:?}");
    assert!(w.values().all(|v| (0.0..=1.0).contains(v)));
    assert_eq!(s.evaluated().rest, rest, "posing leaves the identity alone");

    average(&mut s);
    run(&mut s, json!({ "type": "move_handles", "target": "expression", "moves": [{ "handle": "chin", "displacement": [0, -15, 0] }] }));
    assert!(s.document().expression.weights["jaw_drop"] > 0.25);
}

#[test]
fn blink_covers_the_eyeball() {
    let mut s = session();
    let m = model();
    for preset in ["mira", "naoki", "amara", "average"] {
        run(&mut s, json!({ "type": "new_character", "preset": preset }));
        for w in [0.25, 0.5, 0.75, 1.0] {
            run(&mut s, json!({ "type": "set_expression", "weights": { "eyes_closed": w } }));
            for g in &m.lids {
                let eye = s.evaluated().eyes[g.eye];
                let d = s.evaluated().posed[g.vertex].distance(eye.center);
                assert!(d >= eye.radius * g.ratio * 0.9999, "{preset} at {w}: lid is inside the eye");
            }
        }
    }
}

#[test]
fn gaze_turns_the_eyes_together() {
    let mut s = session();
    let front = |s: &daydream_core::Session, eye: u8| {
        let m = s.model();
        let e = usize::from(eye == 3);
        let tri = m.triangles.iter().zip(&m.triangle_part).filter(|(_, p)| **p == eye).map(|(t, _)| t[0] as usize);
        let v = tri.max_by(|a, b| m.positions[*a].z.total_cmp(&m.positions[*b].z)).unwrap();
        s.evaluated().posed[v] - s.evaluated().eyes[e].center
    };
    let before = [front(&s, 2), front(&s, 3)];
    run(&mut s, json!({ "type": "set_gaze", "yaw": 20, "pitch": 10 }));
    for (eye, was) in [2, 3].into_iter().zip(before) {
        let d = front(&s, eye) - was;
        assert!(d.x > 0.003 && d.y > 0.001, "{d}");
    }
}

#[test]
fn variation_with_no_amount_keeps_every_preset() {
    let mut s = session();
    let presets: Vec<_> = s.model().presets.iter().map(|p| p.id.clone()).collect();
    for preset in presets {
        run(&mut s, json!({ "type": "new_character", "preset": preset }));
        let before = s.document().identity.components.clone();
        run(&mut s, json!({ "type": "randomize", "seed": 7, "amount": 0.0 }));
        assert_eq!(s.document().identity.components, before, "{preset}");
    }
}
