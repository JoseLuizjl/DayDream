mod common;

use common::*;
use daydream_core::groom::brush::{GroomBrush, GroomTool};
use daydream_core::groom::carry::{carry, place};
use daydream_core::groom::field::Field;
use daydream_core::groom::live::Live;
use daydream_core::groom::sim::{Air, Motion, Placement, Sim};
use daydream_core::groom::strands::{Strands, build, draft, length, shaped};
use daydream_core::groom::styles::STYLES;
use daydream_core::groom::{Area, Attach, Group, Paint};
use daydream_core::pick::Ray;
use daydream_core::view::ViewPatch;
use daydream_core::{Origin, Session};
use glam::Vec3;
use serde_json::json;

fn styled(style: &str) -> Session {
    let mut s = session();
    average(&mut s);
    run(&mut s, json!({ "type": "set_hairstyle", "style": style }));
    s
}

fn group<'a>(s: &'a Session, id: &str) -> &'a Group {
    s.document().hair.group(id).unwrap()
}

struct Rig {
    sim: Sim,
    rest: Vec<Vec3>,
    field: Field,
    per: usize,
}

fn rig(s: &Session, id: &str) -> Rig {
    let g = group(s, id);
    let guides = shaped(g);
    let field = Field::new(s.model(), &s.evaluated().posed);
    let rest = carry(s.model(), &guides, g.attach, &s.evaluated().posed);
    Rig { sim: Sim::new(g, guides.per, rest.clone(), &field), rest, field, per: guides.per }
}

impl Rig {
    fn run(&mut self, seconds: f32, place: &dyn Fn(f32) -> Placement, air: Air) {
        for _ in 0..(seconds * 60.0) as usize {
            self.sim.step(1.0 / 60.0, place, air, &self.field, false);
        }
    }
    fn drift(&self) -> f32 {
        reach(&self.rest, self.sim.points())
    }
}

const STILL: &dyn Fn(f32) -> Placement = &|_| Placement::REST;

#[test]
fn every_style_builds_clean_strands() {
    let m = model();
    let mut buried = Vec::new();
    for style in STYLES {
        for g in daydream_core::groom::styles::make(&m, style.id).unwrap() {
            let t = std::time::Instant::now();
            let s = build(&m, &g);
            println!(
                "{:>12} {:<18} {:>6} strands x {:>2}, {:>4} guides, {:>5.0} ms",
                style.id,
                g.name,
                s.count(),
                s.per,
                s.guides.count(),
                t.elapsed().as_secs_f64() * 1e3
            );
            assert!(s.count() > 100, "{} has {} strands", style.id, s.count());
            assert!(s.points.iter().all(|p| p.is_finite() && p.length() < 1.0), "{} leaves the scene", style.id);
            assert_eq!(s.points.len(), s.count() * s.per);
            assert_eq!(s.light.len(), s.points.len());
            if ["long", "straight", "bob"].contains(&style.id) {
                // Between the brows and the lips, where strands from both sides
                // of a part would average out.
                let over = |p: &&Vec3| p.x.abs() < 0.035 && p.z > 0.08 && p.y > 0.24 && p.y < 0.31;
                assert_eq!(s.points.iter().filter(over).count(), 0, "{} hangs in the face", style.id);
            }
            assert!(s.guide.iter().flatten().all(|k| (*k as usize) < s.guides.count()));
            let depth = |p: &Vec3| -m.skin_field().distance(*p) * 1e3;
            let deepest = s.points.iter().max_by(|a, b| depth(a).total_cmp(&depth(b))).unwrap();
            if !g.direct && depth(deepest) > 2.5 {
                let share = s.points.iter().filter(|p| depth(p) > 2.5).count() as f32 / s.points.len() as f32;
                buried.push(format!("{} {}: {:.1} mm at {:.0}, {:.2} %", style.id, g.name, depth(deepest), *deepest * 1e3, share * 100.0));
            }
        }
    }
    assert!(buried.is_empty(), "inside the head:\n{}", buried.join("\n"));
}

#[test]
fn building_is_reproducible() {
    let s = styled("curls");
    let g = group(&s, "hair");
    assert_eq!(build(s.model(), g).points, build(s.model(), g).points);
    let mut other = g.clone();
    assert_eq!(other.strand_key(), g.strand_key());
    other.seed += 1;
    assert_ne!(other.strand_key(), g.strand_key());
    assert_ne!(build(s.model(), &other).points, build(s.model(), g).points);
}

#[test]
fn hair_at_rest_does_not_sag() {
    for style in ["crop", "bob", "straight", "ringlets", "curls", "coils", "box_braids"] {
        let s = styled(style);
        let mut r = rig(&s, "hair");
        r.run(1.5, STILL, Air::default());
        assert!(r.drift() < 0.5, "{style} moves {:.2} mm on its own", r.drift());
    }
}

#[test]
fn motion_keeps_length_and_stays_out_of_the_head() {
    for (style, motion) in [("straight", Motion::Shake), ("ringlets", Motion::Turn), ("bob", Motion::Nod), ("box_braids", Motion::Walk)] {
        let s = styled(style);
        let mut r = rig(&s, "hair");
        let long: Vec<f32> = r.rest.chunks_exact(r.per).map(length).collect();
        let mut farthest = 0.0f32;
        for _ in 0..180 {
            r.sim.step(1.0 / 60.0, &|t| motion.at(t), Air { speed: 4.0, direction: 60.0 }, &r.field, false);
            farthest = farthest.max(r.drift());
        }
        let p = r.sim.points();
        assert!(p.iter().all(|p| p.is_finite()));
        assert!(farthest > 5.0, "{style} should move, moved {farthest:.1} mm");
        let give = if style == "ringlets" { 1.6 } else { 1.02 };
        for (line, was) in p.chunks_exact(r.per).zip(&long) {
            let ratio = length(line) / was;
            assert!((0.96..give).contains(&ratio), "{style} changes length by {ratio:.3}");
        }
        let deepest = p.iter().map(|p| r.field.distance(*p)).fold(f32::MAX, f32::min);
        assert!(deepest > -0.004, "{style} enters the head by {:.1} mm", -deepest * 1e3);
    }
}

#[test]
fn hair_comes_back_after_being_disturbed() {
    for style in ["straight", "curls"] {
        let s = styled(style);
        let mut r = rig(&s, "hair");
        r.run(1.0, STILL, Air { speed: 9.0, direction: 90.0 });
        let pushed = r.drift();
        r.run(5.0, STILL, Air::default());
        assert!(pushed > 4.0, "{style} moved only {pushed:.1} mm in the wind");
        // Hair blown across the head may still slide back; the rest is calm.
        let was = r.sim.points().to_vec();
        r.sim.step(1.0 / 60.0, STILL, Air::default(), &r.field, false);
        let restless = was.iter().zip(r.sim.points()).filter(|(a, b)| a.distance(**b) * 60.0 > 0.05).count() as f32 / was.len() as f32;
        assert!(restless < 0.02, "{:.1} % of {style} still moves", restless * 100.0);
        assert!(r.sim.speed() < 1.5, "{style} still moves at {:.3} m/s", r.sim.speed());
        let mean = r.rest.iter().zip(r.sim.points()).map(|(a, b)| a.distance(*b)).sum::<f32>() / r.rest.len() as f32 * 1e3;
        assert!(mean < 0.25 * pushed, "{style} stays {mean:.1} mm away after {pushed:.1} mm");
    }
}

#[test]
fn hair_shades_the_skin_below_it() {
    let s = styled("bob");
    let m = s.model();
    let shade = build(m, group(&s, "hair")).shade;
    assert_eq!(shade.len(), m.positions.len());
    let open = |x: f32, y: f32, z: f32| {
        let at = Vec3::new(x, y, z) * 1e-3;
        let k = (0..shade.len()).min_by(|a, b| m.positions[*a].distance(at).total_cmp(&m.positions[*b].distance(at))).unwrap();
        shade[k][0] as f32 / 255.0
    };
    let (crown, nose) = (open(0.0, 407.0, 0.0), open(0.0, 262.0, 140.0));
    assert!(crown < 0.4 && nose > 0.9, "crown {crown}, nose {nose}");
    assert!(build(m, group(&s, "brows")).shade.is_empty());
}

#[test]
fn drawing_follows_the_guides() {
    let s = styled("long");
    let g = group(&s, "hair");
    let strands = build(s.model(), g);
    let still = carry(s.model(), &strands.guides, g.attach, &s.model().positions);
    let same = place(s.model(), g.attach, &strands, &still, &s.model().positions);
    assert!(reach(&strands.points, &same) < 0.05, "strands move {} mm at rest", reach(&strands.points, &same));
    // Roots stay on the skin of a different head.
    let posed = &s.evaluated().posed;
    let now = carry(s.model(), &strands.guides, g.attach, posed);
    let drawn = place(s.model(), g.attach, &strands, &now, posed);
    for (k, line) in drawn.chunks_exact(strands.per).enumerate().step_by(97) {
        let root = (0..3).map(|i| posed[strands.root[k][i] as usize] * strands.bary[k][i]).sum::<Vec3>();
        assert!(line[0].distance(root) < 1e-5);
    }
}

#[test]
fn styles_replace_their_area_and_keep_color() {
    let mut s = styled("bob");
    run(&mut s, json!({ "type": "set_hair", "group": "scalp", "changes": { "material": { "melanin": 0.33, "dye": 0.5 } } }));
    run(&mut s, json!({ "type": "set_hairstyle", "style": "ponytail" }));
    let hair: Vec<_> = s.document().hair.in_area(Area::Scalp).collect();
    assert_eq!(hair.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["hair", "tail"]);
    assert!(hair.iter().all(|g| g.material.melanin == 0.33 && g.material.dye == 0.5));
    assert_eq!(hair[1].attach, Attach::Tie);
    run(&mut s, json!({ "type": "set_hairstyle", "style": "full_beard" }));
    assert!(s.document().hair.in_area(Area::Beard).all(|g| g.material.melanin == 0.33));
    run(&mut s, json!({ "type": "remove_hair", "group": "scalp" }));
    assert_eq!(s.document().hair.in_area(Area::Scalp).count(), 0);
    assert!(s.document().hair.in_area(Area::Beard).count() == 1);
    s.undo().unwrap();
    assert_eq!(s.document().hair.in_area(Area::Scalp).count(), 2);
}

#[test]
fn grooming_edits_guides_and_undoes() {
    let mut s = styled("straight");
    let start = s.document().hair.clone();
    let tip = |s: &Session| {
        let g = &group(s, "hair").guides;
        (0..g.count()).map(|k| length(g.guide(k))).collect::<Vec<_>>()
    };
    let before = tip(&s);
    let cut = json!({ "type": "groom_hair", "group": "hair", "strokes": [{ "tool": "cut", "radius": 60, "strength": 1, "symmetric": true, "at": { "point": [80, 130, 0] } }] });
    run(&mut s, cut);
    let after = tip(&s);
    assert!(after.iter().zip(&before).any(|(a, b)| *a < 0.8 * b), "nothing was cut");
    assert!(after.iter().zip(&before).all(|(a, b)| *a <= b * 1.001));
    run(
        &mut s,
        json!({ "type": "groom_hair", "group": "hair", "strokes": [
        { "tool": "comb", "radius": 50, "strength": 1, "at": { "handle": "temple_l" }, "displacement": [30, 0, -20] },
        { "tool": "curl", "radius": 90, "strength": 1, "at": { "handle": "forehead" } }
    ] }),
    );
    let g = &group(&s, "hair").guides;
    assert!(g.paint.iter().any(|p| p[1] > 1.2), "curl was not brushed on");
    run(&mut s, json!({ "type": "reset_hair", "group": "hair" }));
    assert_eq!(group(&s, "hair").guides, start.groups[0].guides);
    for _ in 0..3 {
        s.undo().unwrap();
    }
    assert_eq!(s.document().hair, start);
}

#[test]
fn a_draft_is_a_part_of_the_strands() {
    let s = styled("long");
    let g = group(&s, "hair");
    let (all, some) = (build(s.model(), g), draft(s.model(), g));
    assert!((0.24..0.26).contains(&(some.count() as f32 / all.count() as f32)));
    assert!(reach(some.strand(9), all.strand(9)) < 1e-6, "strands moved");
    let cover = |s: &Strands| s.width.iter().sum::<f32>();
    assert!((0.95..1.05).contains(&(cover(&some) / cover(&all))));
}

#[test]
fn hair_can_be_brushed_thicker_and_thinner() {
    for area in ["hair", "brows"] {
        let count = |density: f32, paint: f32| {
            let s = styled("crop");
            let mut g = group(&s, area).clone();
            g.shape.density = density;
            let mut guides = (*g.guides).clone();
            guides.paint.iter_mut().for_each(|p| p[Paint::Density as usize] = paint);
            g.guides = std::sync::Arc::new(guides);
            (build(s.model(), &g).count() as f32, build(s.model(), &g).points[0])
        };
        let ((one, first), (half, _), (double, same)) = (count(1.0, 1.0), count(1.0, 0.5), count(1.0, 2.0));
        assert!((0.45..0.55).contains(&(half / one)), "{area}: {half} of {one}");
        assert!((1.7..2.01).contains(&(double / one)), "{area}: {double} from {one}");
        assert_eq!(first, same, "{area}: thicker hair moved the hairs that were there");
    }
    let mut s = styled("bob");
    let before = build(s.model(), group(&s, "hair")).count();
    let thicken = json!({ "tool": "density", "radius": 80, "strength": 1, "at": { "point": [80, 330, 0] } });
    run(&mut s, json!({ "type": "groom_hair", "group": "hair", "strokes": [thicken] }));
    assert!(build(s.model(), group(&s, "hair")).count() > before);
}

#[test]
fn combing_keeps_length() {
    let mut s = styled("bob");
    let long = |s: &Session| {
        let g = &group(s, "hair").guides;
        (0..g.count()).map(|k| length(g.guide(k))).collect::<Vec<_>>()
    };
    let before = long(&s);
    let brush = GroomBrush { tool: GroomTool::Comb, radius: 40.0, strength: 1.0, invert: false, symmetric: false };
    let ray = |x: f32| Ray { origin: Vec3::new(x, 0.33, 1.0), direction: Vec3::NEG_Z };
    assert!(s.begin_groom("hair", brush, ray(0.0)).unwrap().is_some());
    for k in 1..12 {
        s.move_groom(ray(k as f32 * 0.006), 1.0).unwrap();
    }
    s.commit(Origin::Interface).unwrap();
    assert_eq!(s.status().undo.as_deref(), Some("Comb hair"));
    let after = long(&s);
    assert!(before.iter().zip(&after).all(|(a, b)| (a - b).abs() < 0.03 * a), "combing stretched hair");
    assert_ne!(before, after);
}

#[test]
fn settling_with_a_tilted_head_moves_hair() {
    let mut s = styled("straight");
    let before = group(&s, "hair").guides.clone();
    run(&mut s, json!({ "type": "settle_hair", "group": "hair", "seconds": 1.0, "lean": [0, 0, 40] }));
    let after = &group(&s, "hair").guides;
    assert!(reach(&before.points, &after.points) > 10.0);
    assert_eq!(before.root, after.root);
    let still = json!({ "type": "settle_hair", "group": "brows" });
    assert!(s.execute(&command(still), Origin::Agent).is_err(), "brows do not move");
}

#[test]
fn hanging_hair_lies_on_the_head() {
    for style in ["side_part", "slick_back", "bob", "straight", "long", "ringlets", "box_braids", "locs"] {
        let s = styled(style);
        let field = Field::new(s.model(), &s.model().positions);
        let mut far: Vec<f32> = group(&s, "hair").guides.points.iter().filter(|p| p.y > 0.27).map(|p| field.distance(*p)).collect();
        far.sort_by(f32::total_cmp);
        let most = far[far.len() * 95 / 100];
        assert!(most < 0.028, "{style} stands {:.0} mm off the head", most * 1e3);
        let face = |p: &&Vec3| p.x.abs() < 0.040 && p.z > 0.075 && p.y > 0.20 && p.y < 0.315;
        let throat = |p: &&Vec3| p.x.abs() < 0.030 && p.z > 0.055 && p.y > 0.10 && p.y < 0.18;
        let over = group(&s, "hair").guides.points.iter().filter(|p| face(p) || throat(p)).count();
        assert_eq!(over, 0, "{style} hangs in front of the face or throat");
    }
}

#[test]
fn settling_lets_raised_hair_fall() {
    let mut s = styled("bob");
    let lift = json!({ "tool": "lift", "radius": 60, "strength": 1, "at": { "point": [80, 330, 0] } });
    run(&mut s, json!({ "type": "groom_hair", "group": "hair", "strokes": [lift] }));
    let height =
        |s: &Session| group(s, "hair").guides.points.iter().map(|p| p.y).sum::<f32>() / group(s, "hair").guides.points.len() as f32;
    let raised = height(&s);
    run(&mut s, json!({ "type": "settle_hair", "group": "hair", "seconds": 1.0 }));
    assert!(height(&s) < raised - 1e-3, "{} then {}", raised, height(&s));
}

#[test]
fn invalid_hair_edits_change_nothing() {
    let mut s = styled("bob");
    let before = s.document().clone();
    for bad in [
        json!({ "type": "set_hairstyle", "style": "mullet" }),
        json!({ "type": "remove_hair", "group": "tail" }),
        json!({ "type": "set_hair", "group": "hair", "changes": { "shape": { "density": 9 } } }),
        json!({ "type": "set_hair", "group": "hair", "changes": { "attach": "tie" } }),
        json!({ "type": "groom_hair", "group": "hair", "strokes": [] }),
        json!({ "type": "groom_hair", "group": "hair", "strokes": [{ "tool": "comb", "radius": 30, "strength": 1, "at": { "handle": "forehead" } }] }),
        json!({ "type": "groom_hair", "group": "hair", "strokes": [{ "tool": "lift", "radius": 5, "strength": 1, "at": { "point": [0, 900, 0] } }] }),
        json!({ "type": "settle_hair", "group": "hair", "seconds": 60 }),
    ] {
        assert!(s.execute(&command(bad.clone()), Origin::Agent).is_err(), "{bad} should be rejected");
        assert_eq!(s.document(), &before, "{bad} left a change");
    }
}

#[test]
fn live_motion_follows_the_view() {
    let mut s = styled("ponytail");
    s.set_view(&ViewPatch { simulate_hair: Some(true), motion: Some(Motion::Shake), ..Default::default() }).unwrap();
    let mut live = Live::default();
    live.update(s.hair_input(None).unwrap());
    assert!(s.hair_input(live.revision()).is_none(), "an unchanged state is not copied again");
    let start = live.shapes();
    assert_eq!(start.len(), 1, "only the tail moves");
    (0..60).for_each(|_| live.step(1.0 / 60.0));
    assert!(live.moving());
    let now = live.shapes();
    assert!(reach(&start[0].1, &now[0].1) > 5.0);
    // A material change does not restart the motion.
    run(&mut s, json!({ "type": "set_hair", "group": "tail", "changes": { "material": { "melanin": 0.1 } } }));
    live.update(s.hair_input(live.revision()).unwrap());
    assert_eq!(live.shapes(), now);
    s.keep_hair(&now, Origin::Interface).unwrap();
    assert_eq!(s.status().undo.as_deref(), Some("Keep hair shape"));
}

#[test]
fn threads_do_not_change_the_motion() {
    let s = styled("bob");
    let [one, all] = [true, false].map(|alone| {
        let mut r = rig(&s, "hair");
        for _ in 0..30 {
            r.sim.step(1.0 / 60.0, &|t| Motion::Shake.at(t), Air { speed: 3.0, direction: 20.0 }, &r.field, alone);
        }
        r.sim.points().to_vec()
    });
    assert_eq!(one, all);
}

/// Prints the cost of one frame. Only meaningful on an idle machine.
#[test]
#[ignore = "measures time: cargo test --test hair -- --ignored --nocapture"]
fn simulation_is_fast() {
    for (style, alone) in ["crop", "straight", "ringlets"].into_iter().flat_map(|s| [(s, false), (s, true)]) {
        let s = styled(style);
        let mut r = rig(&s, "hair");
        let mut ms: Vec<f64> = (0..60)
            .map(|_| {
                let t = std::time::Instant::now();
                r.sim.step(1.0 / 60.0, &|t| Motion::Turn.at(t), Air { speed: 3.0, direction: 0.0 }, &r.field, alone);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!("{style}, alone {alone}: {} points, best {:.2} ms, median {:.2} ms, p90 {:.2} ms", r.rest.len(), ms[0], ms[30], ms[54]);
    }
}

/// Prints the cost of building strands again after a setting changed.
#[test]
#[ignore = "measures time: cargo test --test hair -- --ignored --nocapture"]
fn building_is_fast() {
    for style in ["crop", "bob", "ringlets", "long_fur"] {
        let s = styled(style);
        let g = s.document().hair.groups.iter().find(|g| g.style == style).unwrap();
        let best = |make: &dyn Fn() -> Strands| {
            let time = |_| {
                let t = std::time::Instant::now();
                assert!(make().count() > 100);
                t.elapsed().as_secs_f64() * 1e3
            };
            (0..6).map(time).fold(f64::MAX, f64::min)
        };
        println!("{style:>10} {:>5.0} ms, draft {:>4.0} ms", best(&|| build(s.model(), g)), best(&|| draft(s.model(), g)));
    }
}
