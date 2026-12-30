//! Current guide positions for the viewport, simulated or still.

use std::sync::Arc;

use glam::Vec3;
use serde_json::{Value, json};

use super::carry::{carry, turns};
use super::field::Field;
use super::sim::{Air, Motion, Placement, Sim, squeeze};
use super::strands::shaped;
use super::{Attach, Group, Guides};
use crate::model::Model;
use crate::scene::Bundle;
use crate::view::HairView;

/// What the motion depends on.
pub struct Input {
    pub model: Arc<Model>,
    pub revision: u64,
    pub groups: Vec<Group>,
    pub posed: Vec<Vec3>,
    pub view: HairView,
}

struct Body {
    group: Group,
    guides: Guides,
    /// Groomed guides on the current head.
    rest: Vec<Vec3>,
    sim: Option<Sim>,
}

#[derive(Default)]
pub struct Live {
    input: Option<Input>,
    field: Option<Field>,
    bodies: Vec<Body>,
}

impl Live {
    pub fn revision(&self) -> Option<u64> {
        self.input.as_ref().map(|i| i.revision)
    }

    /// Take over a new state, keeping hair in motion where possible.
    pub fn update(&mut self, next: Input) {
        let moved = self.input.as_ref().is_none_or(|old| old.posed != next.posed);
        let running = next.view.simulate;
        if moved || !running {
            self.field = None;
        }
        if running && self.field.is_none() {
            self.field = Some(Field::new(&next.model, &next.posed));
        }
        let mut old = std::mem::take(&mut self.bodies);
        for group in next.groups.iter().filter(|g| g.visible && g.attach != Attach::Skin) {
            let was = old.iter().position(|b| b.group.id == group.id).map(|k| old.swap_remove(k));
            let same =
                was.as_ref().is_some_and(|b| Arc::ptr_eq(&b.group.guides, &group.guides) && b.group.shape.length == group.shape.length);
            let (guides, rest) = match &was {
                Some(b) if same && !moved => (b.guides.clone(), b.rest.clone()),
                _ => {
                    let guides = shaped(group);
                    let rest = carry(&next.model, &guides, group.attach, &next.posed);
                    (guides, rest)
                }
            };
            let sim = self.field.as_ref().filter(|_| running && group.moves()).map(|field| {
                let mut sim = Sim::new(group, guides.per, rest.clone(), field);
                if let Some(old) = was.and_then(|b| b.sim) {
                    sim.resume(&old);
                }
                sim
            });
            self.bodies.push(Body { group: group.clone(), guides, rest, sim });
        }
        self.input = Some(next);
    }

    pub fn step(&mut self, dt: f32) {
        let (Some(input), Some(field)) = (&self.input, &self.field) else {
            return;
        };
        let (motion, air) = (input.view.motion, Air { speed: input.view.wind, direction: input.view.wind_direction });
        for sim in self.bodies.iter_mut().filter_map(|b| b.sim.as_mut()) {
            sim.step(dt, &|t| motion.at(t), air, field);
        }
    }

    /// Whether another frame would look different.
    pub fn moving(&self) -> bool {
        let Some(input) = &self.input else {
            return false;
        };
        let driven = input.view.motion != Motion::Still || input.view.wind > 0.0;
        self.bodies.iter().filter_map(|b| b.sim.as_ref()).any(|s| driven || s.speed() > 2e-3)
    }

    /// Simulated guides by group id, on the current head.
    pub fn shapes(&self) -> Vec<(String, Vec<Vec3>)> {
        self.bodies.iter().filter_map(|b| b.sim.as_ref().map(|s| (b.group.id.clone(), s.points().to_vec()))).collect()
    }

    /// Two texels per guide point: position with curl width, and rotation
    /// since the groom.
    pub fn packet(&self) -> Vec<u8> {
        let mut out = Bundle::default();
        let mut groups: Vec<Value> = Vec::new();
        let mut texels: Vec<[f32; 4]> = Vec::new();
        let mut placement = Placement::REST;
        if let Some(input) = &self.input {
            for b in &self.bodies {
                let now = b.sim.as_ref().map_or(b.rest.as_slice(), |s| s.points());
                let turn = turns(&input.model, &b.guides, now, &input.posed, b.group.attach);
                let stretch = b.sim.as_ref().map(Sim::stretch);
                groups.push(json!({ "id": b.group.id, "offset": texels.len(), "guides": b.guides.count(), "per": b.guides.per }));
                for (k, (p, q)) in now.iter().zip(&turn).enumerate() {
                    let width = stretch.as_ref().map_or(1.0, |s| squeeze(&b.group, s[k]));
                    texels.push([p.x, p.y, p.z, width]);
                    texels.push(q.to_array());
                }
                if let Some(s) = &b.sim {
                    placement = s.placement();
                }
            }
        }
        out.put("pose", "f32", texels.iter().flatten().map(|v| v.to_le_bytes()));
        out.finish(json!({ "revision": self.revision(), "moving": self.moving(), "placement": placement.matrix(), "groups": groups }))
    }
}
