//! The single owner of a character and its history.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use serde::Serialize;

use crate::command::{self, Command, HandleMove, RigTarget};
use crate::document::{Configuration, Document};
use crate::error::{Error, Result};
use crate::evaluate::Evaluator;
use crate::groom::brush::{GroomBrush, Reach};
use crate::groom::carry::carry;
use crate::groom::edit::{self, Ground};
use crate::groom::field::Field;
use crate::groom::live::Input;
use crate::model::Model;
use crate::pick::{self, Hit, Ray};
use crate::sculpt::{self, Brush, Footprint, Surface, Tool};
use crate::view::{View, ViewPatch};

const HISTORY: usize = 200;
/// An agent that leaves a group open this long no longer blocks the interface.
const ABANDONED: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Interface,
    Agent,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntry {
    pub label: String,
    pub origin: Origin,
    #[serde(skip)]
    before: Document,
}

struct Transaction {
    label: String,
    origin: Origin,
    before: Document,
    touched: Instant,
}

enum Gesture {
    Stroke { brush: Brush, prints: Vec<Footprint>, start: Arc<Vec<Vec3>>, from: Vec3, plane: Vec3 },
    Handle { id: String, target: RigTarget, symmetric: bool },
    Groom { group: String, brush: GroomBrush, last: Vec3, plane: Vec3, field: Box<Field> },
}

/// What changed since the previous frame a client saw.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub revision: u64,
    pub view_revision: u64,
    pub undo: Option<String>,
    pub redo: Option<String>,
    pub undo_depth: usize,
    pub dirty: bool,
    pub editing: Option<String>,
    /// Who holds the open edit.
    pub editor: Option<Origin>,
}

pub struct Session {
    model: Arc<Model>,
    doc: Document,
    eval: Evaluator,
    view: View,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    transaction: Option<Transaction>,
    gesture: Option<Gesture>,
    revision: u64,
    view_revision: u64,
    saved_revision: u64,
    sent: Vec<Vec3>,
}

impl Session {
    pub fn new(model: Arc<Model>) -> Result<Self> {
        let first = model.presets.first().ok_or_else(|| Error::Asset("head.dda".into(), "no presets".into()))?;
        let doc = command::new_document(&model, &first.id, Configuration::default())?;
        Ok(Self::with_document(model, doc, View::default()))
    }

    fn with_document(model: Arc<Model>, doc: Document, view: View) -> Self {
        let mut eval = Evaluator::default();
        eval.update(&model, &doc);
        Self {
            model,
            doc,
            eval,
            view,
            undo: Vec::new(),
            redo: Vec::new(),
            transaction: None,
            gesture: None,
            revision: 1,
            view_revision: 1,
            saved_revision: 1,
            sent: Vec::new(),
        }
    }

    /// Replace the project and forget the history.
    pub fn open(&mut self, doc: Document, view: View) -> Result<()> {
        self.ensure_idle(None)?;
        let (revision, view_revision) = (self.revision + 1, self.view_revision + 1);
        *self = Self::with_document(self.model.clone(), doc, view);
        self.revision = revision;
        self.view_revision = view_revision;
        self.saved_revision = revision;
        Ok(())
    }

    pub fn model(&self) -> &Arc<Model> {
        &self.model
    }
    pub fn document(&self) -> &Document {
        &self.doc
    }
    pub fn evaluated(&self) -> &Evaluator {
        &self.eval
    }
    pub fn view(&self) -> &View {
        &self.view
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn history(&self) -> &[HistoryEntry] {
        &self.undo
    }

    pub fn mark_saved(&mut self, revision: u64) {
        self.saved_revision = revision;
    }

    /// Treat the current state as unsaved, as after a crash recovery.
    pub fn mark_unsaved(&mut self) {
        self.saved_revision = 0;
    }

    pub fn status(&self) -> Status {
        Status {
            revision: self.revision,
            view_revision: self.view_revision,
            undo: self.undo.last().map(|e| e.label.clone()),
            redo: self.redo.last().map(|e| e.label.clone()),
            undo_depth: self.undo.len(),
            dirty: self.revision != self.saved_revision,
            editing: self.transaction.as_ref().map(|t| t.label.clone()),
            editor: self.transaction.as_ref().map(|t| t.origin),
        }
    }

    pub fn set_view(&mut self, patch: &ViewPatch) -> Result<()> {
        self.view.apply(patch, &self.model, &self.doc, &self.eval)?;
        self.view_revision += 1;
        Ok(())
    }

    /// Apply one edit. It either succeeds completely or changes nothing.
    pub fn execute(&mut self, command: &Command, origin: Origin) -> Result<()> {
        self.execute_all(std::slice::from_ref(command), &command.label(), origin)
    }

    /// Apply several edits as one undo step, all or nothing.
    pub fn execute_all(&mut self, commands: &[Command], label: &str, origin: Origin) -> Result<()> {
        self.ensure_idle(Some(origin))?;
        let before = self.doc.clone();
        let mut next = before.clone();
        for (k, c) in commands.iter().enumerate() {
            if let Err(e) = c.apply(&self.model, &mut next, &mut self.eval) {
                self.eval.update(&self.model, &self.doc);
                return Err(match e {
                    e if commands.len() == 1 => e,
                    e => Error::Invalid(format!("edit {} of {} failed, nothing was changed: {e}", k + 1, commands.len())),
                });
            }
        }
        self.doc = next;
        self.refresh(&before);
        if self.transaction.is_none() {
            self.record(label.to_owned(), origin, before);
        }
        Ok(())
    }

    /// Start collecting edits into one undo step.
    pub fn begin(&mut self, label: &str, origin: Origin) -> Result<()> {
        self.ensure_idle(Some(origin))?;
        if let Some(t) = &self.transaction {
            return Err(Error::Busy(t.label.clone()));
        }
        self.transaction = Some(Transaction { label: label.to_owned(), origin, before: self.doc.clone(), touched: Instant::now() });
        Ok(())
    }

    pub fn commit(&mut self, origin: Origin) -> Result<()> {
        self.ensure_idle(Some(origin))?;
        self.finish_group();
        Ok(())
    }

    /// Abandon the open group and restore the state from before it.
    pub fn cancel(&mut self, origin: Origin) -> Result<()> {
        self.ensure_idle(Some(origin))?;
        self.gesture = None;
        if let Some(t) = self.transaction.take() {
            let old = std::mem::replace(&mut self.doc, t.before);
            self.refresh(&old);
        }
        Ok(())
    }

    pub fn undo(&mut self) -> Result<Option<String>> {
        self.ensure_idle(None)?;
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };
        let old = std::mem::replace(&mut self.doc, entry.before);
        self.refresh(&old);
        self.redo.push(HistoryEntry { label: entry.label.clone(), origin: entry.origin, before: old });
        Ok(Some(entry.label))
    }

    pub fn redo(&mut self) -> Result<Option<String>> {
        self.ensure_idle(None)?;
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };
        let old = std::mem::replace(&mut self.doc, entry.before);
        self.refresh(&old);
        self.undo.push(HistoryEntry { label: entry.label.clone(), origin: entry.origin, before: old });
        Ok(Some(entry.label))
    }

    pub fn pick(&self, ray: Ray) -> Option<Hit> {
        pick::cast(&self.model, self.doc.configuration, &self.eval.posed, ray)
    }

    /// Begin an interactive brush stroke under the pointer.
    pub fn begin_stroke(&mut self, brush: Brush, ray: Ray) -> Result<Option<Hit>> {
        brush.validate()?;
        if !self.doc.sculpt.enabled {
            return Err(Error::Invalid("the sculpt layer is hidden; enable it before sculpting".into()));
        }
        let Some(hit) = self.pick(ray) else {
            return Ok(None);
        };
        self.begin(&format!("{:?}", brush.tool), Origin::Interface)?;
        let prints = self.footprints(&hit, &brush);
        self.gesture = Some(Gesture::Stroke {
            brush,
            prints,
            start: self.doc.sculpt.delta.clone(),
            from: hit.position,
            plane: ray.direction.normalize_or(Vec3::NEG_Z),
        });
        Ok(Some(hit))
    }

    fn footprints(&self, hit: &Hit, brush: &Brush) -> Vec<Footprint> {
        let normals = self.eval.posed_normals(&self.model);
        let surface = self.surface(&normals);
        surface.footprints(hit.vertex, hit.position, brush)
    }

    fn surface<'a>(&'a self, normals: &'a [Vec3]) -> Surface<'a> {
        Surface { model: &self.model, rest: &self.eval.rest, posed: &self.eval.posed, normals }
    }

    /// Continue the stroke. `frames` is the elapsed time in 60ths of a second,
    /// so brushes build up at the same speed on every display.
    pub fn move_stroke(&mut self, ray: Ray, frames: f32) -> Result<()> {
        let Some(Gesture::Stroke { brush, prints, start, from, plane }) = &self.gesture else {
            return Err(Error::Invalid("no stroke is in progress".into()));
        };
        let before = self.doc.clone();
        let mut delta = self.doc.sculpt.delta.as_ref().clone();
        if brush.tool == Tool::Grab {
            let dir = ray.direction.normalize_or(*plane);
            let slope = dir.dot(*plane);
            if slope < 1e-3 {
                return Ok(());
            }
            let at = ray.origin + dir * ((*from - ray.origin).dot(*plane) / slope);
            sculpt::grab(&self.model, prints, start, (at - *from) * brush.strength, &mut delta);
        } else {
            let mut brush = *brush;
            brush.strength *= frames.clamp(0.25, 4.0);
            let Some(hit) = self.pick(ray) else {
                return Ok(());
            };
            let normals = self.eval.posed_normals(&self.model);
            let surface = self.surface(&normals);
            let prints = surface.footprints(hit.vertex, hit.position, &brush);
            sculpt::dab(&surface, &prints, &brush, &mut delta);
        }
        self.doc.sculpt.delta = Arc::new(delta);
        self.refresh(&before);
        Ok(())
    }

    pub fn begin_handle(&mut self, id: &str, target: RigTarget, symmetric: bool) -> Result<Vec3> {
        let handle = &self.model.handles[self.model.handle(id)?];
        let position = self.eval.posed[handle.vertex];
        let label = match target {
            RigTarget::Shape => format!("Move {}", handle.info.label.to_lowercase()),
            RigTarget::Expression => format!("Pose {}", handle.info.label.to_lowercase()),
        };
        self.begin(&label, Origin::Interface)?;
        self.gesture = Some(Gesture::Handle { id: id.to_owned(), target, symmetric });
        Ok(position)
    }

    /// Drag the active handle to `displacement` meters from where it started.
    pub fn move_handle(&mut self, displacement: Vec3) -> Result<()> {
        let (Some(Gesture::Handle { id, target, symmetric }), Some(t)) = (&self.gesture, &self.transaction) else {
            return Err(Error::Invalid("no rig handle is being dragged".into()));
        };
        let moves = [HandleMove { handle: id.clone(), displacement: (displacement.clamp_length_max(0.09) * 1e3).to_array() }];
        let mut next = self.doc.clone();
        command::move_handles(&self.model, &t.before, &mut next, &moves, *target, *symmetric)?;
        let before = std::mem::replace(&mut self.doc, next);
        self.refresh(&before);
        Ok(())
    }

    /// Begin a groom stroke on one group. Nothing happens when there is
    /// neither skin nor hair under the pointer.
    pub fn begin_groom(&mut self, group: &str, brush: GroomBrush, ray: Ray) -> Result<Option<Vec3>> {
        brush.validate()?;
        self.doc.hair.group(group)?;
        let direction = ray.direction.normalize_or(Vec3::NEG_Z);
        let Some(depth) = self.hair_depth(group, ray.origin, direction, brush.radius * 1e-3)? else {
            return Ok(None);
        };
        self.begin(&format!("{:?} hair", brush.tool), Origin::Interface)?;
        let field = Field::new(&self.model, &self.eval.posed);
        let last = ray.origin + direction * depth;
        self.gesture = Some(Gesture::Groom { group: group.to_owned(), brush, last, plane: direction, field: Box::new(field) });
        Ok(Some(last))
    }

    /// Distance along a ray to the skin, or else to the closest hair.
    fn hair_depth(&self, group: &str, origin: Vec3, direction: Vec3, radius: f32) -> Result<Option<f32>> {
        if let Some(hit) = self.pick(Ray { origin, direction }) {
            return Ok(Some(hit.distance));
        }
        let g = self.doc.hair.group(group)?;
        let line = carry(&self.model, &g.guides, g.attach, &self.eval.posed);
        let near = line.iter().filter_map(|p| {
            let along = (*p - origin).dot(direction);
            ((*p - origin - direction * along).length() < radius).then_some(along)
        });
        Ok(near.min_by(f32::total_cmp))
    }

    pub fn move_groom(&mut self, ray: Ray, frames: f32) -> Result<()> {
        let Some(Gesture::Groom { group, brush, last, plane, field }) = &mut self.gesture else {
            return Err(Error::Invalid("no groom stroke is in progress".into()));
        };
        let direction = ray.direction.normalize_or(*plane);
        let slope = direction.dot(*plane);
        if slope < 1e-3 {
            return Ok(());
        }
        let along = (*last - ray.origin).dot(*plane) / slope;
        let at = ray.origin + direction * along;
        let drag = at - *last;
        *last = at;
        let mut brush = *brush;
        if !matches!(brush.tool, crate::groom::brush::GroomTool::Comb | crate::groom::brush::GroomTool::Part) {
            brush.strength = (brush.strength * frames.clamp(0.25, 4.0)).min(1.0);
        }
        // Hair in front of the head and just behind its outline, but not on
        // the far side.
        let depth = pick::cast(&self.model, self.doc.configuration, &self.eval.posed, Ray { origin: ray.origin, direction })
            .map_or(along + brush.radius * 1e-3, |hit| hit.distance + 0.012);
        let reach = Reach::Beam { origin: ray.origin, direction, depth };
        let before = self.doc.clone();
        let k = self.doc.hair.select(group)?[0];
        let ground = Ground { model: &self.model, posed: &self.eval.posed, field };
        if edit::stroke(&ground, &mut self.doc.hair.groups[k], &brush, reach, drag) {
            self.refresh(&before);
        }
        Ok(())
    }

    /// State for the hair motion preview, unless `known` is current.
    pub fn hair_input(&self, known: Option<u64>) -> Option<Input> {
        let stamp = self.revision << 24 | self.view_revision & 0xFF_FFFF;
        (known != Some(stamp)).then(|| Input {
            model: self.model.clone(),
            revision: stamp,
            groups: self.doc.hair.groups.clone(),
            posed: self.eval.posed.clone(),
            view: self.view.hair,
        })
    }

    /// Make simulated guides, given on the current head, the groomed shape.
    pub fn keep_hair(&mut self, shapes: &[(String, Vec<Vec3>)], origin: Origin) -> Result<()> {
        self.ensure_idle(Some(origin))?;
        let before = self.doc.clone();
        let field = Field::new(&self.model, &self.eval.posed);
        let ground = Ground { model: &self.model, posed: &self.eval.posed, field: &field };
        for (id, points) in shapes {
            if let Some(g) = self.doc.hair.groups.iter_mut().find(|g| g.id == *id) {
                edit::keep(&ground, g, points);
            }
        }
        self.refresh(&before);
        if self.transaction.is_none() {
            self.record("Keep hair shape".into(), origin, before);
        }
        Ok(())
    }

    /// Geometry for the viewport. The first packet, and any packet requested
    /// with `full`, holds every vertex; later ones only what moved.
    ///
    /// Little endian: `[revision u32, kind u32, count u32, 0 u32]`, two eyes
    /// as `[x y z radius] f32`, then `count` indices (u32, sparse only),
    /// positions and normals.
    pub fn geometry(&mut self, full: bool) -> Vec<u8> {
        let (p, n) = (&self.eval.rest, &self.eval.normals);
        let changed: Vec<usize> = if full || self.sent.len() != p.len() {
            Vec::new()
        } else {
            // Normals change one ring beyond the moved vertices.
            let mut touched = vec![false; p.len()];
            for v in (0..p.len()).filter(|v| p[*v] != self.sent[*v]) {
                touched[v] = true;
                self.model.neighbors(v).iter().for_each(|n| touched[*n as usize] = true);
            }
            (0..p.len()).filter(|v| touched[*v]).collect()
        };
        let sparse = !full && self.sent.len() == p.len() && changed.len() * 5 < p.len() * 4;
        let count = if sparse { changed.len() } else { p.len() };
        let mut out = Vec::with_capacity(48 + count * 28);
        for word in [self.revision as u32, u32::from(sparse), count as u32, 0] {
            out.extend(word.to_le_bytes());
        }
        for eye in &self.eval.eyes {
            for f in [eye.center.x, eye.center.y, eye.center.z, eye.radius] {
                out.extend(f.to_le_bytes());
            }
        }
        let ids = || -> Box<dyn Iterator<Item = usize>> {
            if sparse { Box::new(changed.iter().copied()) } else { Box::new(0..count) }
        };
        if sparse {
            changed.iter().for_each(|v| out.extend((*v as u32).to_le_bytes()));
        }
        for q in [p, n] {
            for v in ids() {
                q[v].to_array().iter().for_each(|f| out.extend(f.to_le_bytes()));
            }
        }
        self.sent.clone_from(p);
        out
    }

    fn record(&mut self, label: String, origin: Origin, before: Document) {
        if before == self.doc {
            return;
        }
        self.redo.clear();
        self.undo.push(HistoryEntry { label, origin, before });
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
    }

    /// Close the open group no matter who started it, keeping its edits.
    pub fn take_over(&mut self) {
        self.finish_group();
    }

    /// Fails while someone else has a group of edits open.
    fn ensure_idle(&mut self, origin: Option<Origin>) -> Result<()> {
        match &mut self.transaction {
            Some(t) if Some(t.origin) == origin => t.touched = Instant::now(),
            Some(t) if t.origin == Origin::Agent && origin == Some(Origin::Interface) && t.touched.elapsed() > ABANDONED => {
                self.finish_group();
            }
            Some(t) => return Err(Error::Busy(t.label.clone())),
            None => {}
        }
        Ok(())
    }

    fn finish_group(&mut self) {
        self.gesture = None;
        if let Some(t) = self.transaction.take() {
            self.record(t.label, t.origin, t.before);
        }
    }

    fn refresh(&mut self, before: &Document) {
        let now = &self.doc;
        let same_sculpt = Arc::ptr_eq(&now.sculpt.delta, &before.sculpt.delta) && now.sculpt.amount() == before.sculpt.amount();
        if now.identity == before.identity && same_sculpt {
            if now.expression != before.expression {
                self.eval.update_pose(&self.model, now);
            }
        } else {
            self.eval.update(&self.model, now);
        }
        self.revision += 1;
    }
}
