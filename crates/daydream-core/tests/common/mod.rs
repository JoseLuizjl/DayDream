#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, OnceLock};

use daydream_core::{Command, Model, Origin, Session};
use glam::Vec3;
use serde_json::{Value, json};

pub fn model() -> Arc<Model> {
    static MODEL: OnceLock<Arc<Model>> = OnceLock::new();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/character");
    MODEL.get_or_init(|| Arc::new(Model::load(&assets).expect("assets load"))).clone()
}

pub fn session() -> Session {
    Session::new(model()).expect("session")
}

/// Commands written the way clients send them.
pub fn command(value: Value) -> Command {
    serde_json::from_value(value).expect("valid command")
}

pub fn run(s: &mut Session, value: Value) {
    s.execute(&command(value), Origin::Agent).expect("command succeeds");
}

pub fn average(s: &mut Session) {
    run(s, json!({ "type": "new_character", "preset": "average" }));
}

pub fn handle(s: &Session, id: &str) -> Vec3 {
    let m = s.model();
    s.evaluated().posed[m.handles[m.handle(id).unwrap()].vertex]
}

/// Largest vertex movement in millimeters.
pub fn reach(a: &[Vec3], b: &[Vec3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max) * 1000.0
}
