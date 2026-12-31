//! Guide motion: extended position-based dynamics in the frame of the head.
//!
//! Each guide is an inextensible chain. Per substep a sweep from root to tip
//! bends every segment towards its groomed direction in the frame of the
//! segment before it, and a tridiagonal solve then restores all lengths at
//! once. Hair-hair contact is averaged on a grid.
//!
//! Every force is measured against the groomed state, so hair at rest under
//! an upright head stays exactly where it was groomed.

use std::f32::consts::TAU;

use glam::{Mat3, Quat, Vec3};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::carry::first_frame;
use super::field::Field;
use super::noise::hash;
use super::{Group, Physics};

const SUBSTEPS: usize = 8;
const GRAVITY: f32 = 9.81;
/// Bending stiffness over linear density of a natural hair, in m^4/s^2.
const BENDING: f32 = 1.0e-3;
const CELL: f32 = 0.012;
/// Guides slower than this, in m/s, stop until something moves them.
const SLEEP: f32 = 3e-3;
/// Point about which the head moves.
const PIVOT: Vec3 = Vec3::new(0.0, 0.17, -0.01);

/// Preview movement of the character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    #[default]
    Still,
    Turn,
    Nod,
    Tilt,
    Shake,
    Walk,
}

/// Position of the head as a rotation about the neck and an offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub turn: Quat,
    pub shift: Vec3,
}

impl Placement {
    pub const REST: Self = Self { turn: Quat::IDENTITY, shift: Vec3::ZERO };

    pub fn to_world(self, p: Vec3) -> Vec3 {
        self.turn * (p - PIVOT) + PIVOT + self.shift
    }
    /// Column-major matrix from head to world space.
    pub fn matrix(self) -> [f32; 16] {
        glam::Mat4::from_rotation_translation(self.turn, self.to_world(Vec3::ZERO)).to_cols_array()
    }
}

impl Motion {
    pub fn at(self, t: f32) -> Placement {
        let wave = |hz: f32| (t * hz * TAU).sin();
        // Ease in so that motion never starts with a jolt.
        let e = (t / 0.6).clamp(0.0, 1.0);
        let e = e * e * (3.0 - 2.0 * e);
        let (turn, shift) = match self {
            Self::Still => (Quat::IDENTITY, Vec3::ZERO),
            Self::Turn => {
                // Quick turns with pauses, which show follow-through best.
                let s = (1.6 * wave(0.36)).clamp(-1.0, 1.0);
                (Quat::from_rotation_y(0.85 * e * s), Vec3::ZERO)
            }
            Self::Nod => (Quat::from_rotation_x(0.34 * e * wave(0.8)), Vec3::ZERO),
            Self::Tilt => (Quat::from_rotation_z(0.55 * e * (1.4 * wave(0.22)).clamp(-1.0, 1.0)), Vec3::ZERO),
            Self::Shake => (Quat::from_rotation_y(0.42 * e * wave(1.9)), Vec3::ZERO),
            Self::Walk => {
                let bob = Vec3::new(0.010 * wave(0.95), 0.016 * wave(1.9), 0.0) * e;
                (Quat::from_euler(glam::EulerRot::XYZ, 0.03 * e * wave(1.9), 0.05 * e * wave(0.95), 0.02 * e * wave(0.95)), bob)
            }
        };
        Placement { turn, shift }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Air {
    /// Meters per second.
    pub speed: f32,
    /// Degrees: 0 blows towards the face, 90 from the character's left.
    pub direction: f32,
}

impl Air {
    /// Velocity with gusts, in world space.
    fn at(self, p: Vec3, t: f32) -> Vec3 {
        let (s, c) = self.direction.to_radians().sin_cos();
        let main = Vec3::new(-s, 0.0, -c);
        let lane = p.dot(Vec3::new(c, 0.6, -s)) * 9.0;
        let gust = 0.75 + 0.30 * (t * 1.9 - p.dot(main) * 6.0 + lane).sin() + 0.18 * (t * 5.3 + lane * 1.7).sin();
        let swirl = Vec3::new(c, 0.5, -s) * (0.22 * (t * 3.1 + lane * 1.3).sin());
        (main * gust + swirl) * self.speed
    }
}

/// Constants of one guide point.
struct Link {
    /// Groomed length of the segment that ends here.
    long: f32,
    /// Groomed direction of the segment that starts here, in the frame of
    /// the segment before.
    bend: Vec3,
    /// Stiffness per unit mass, 1/s^2.
    stiff: f32,
    hold: f32,
    gap: f32,
}

pub struct Sim {
    per: usize,
    rest: Vec<Vec3>,
    p: Vec<Vec3>,
    v: Vec<Vec3>,
    link: Vec<Link>,
    first: Vec<Mat3>,
    crowd: Vec<f32>,
    physics: Physics,
    /// Longest a segment may stretch, relative to the groom.
    give: f32,
    slack: f32,
    weight: f32,
    /// The groomed shape already carries its own weight.
    balanced: bool,
    time: f32,
    at: Placement,
}

impl Sim {
    /// `rest` holds the groomed guides on the current head.
    pub fn new(group: &Group, per: usize, rest: Vec<Vec3>, field: &Field) -> Self {
        let (ph, wet) = (group.physics, group.material.wetness);
        let s = &group.shape;
        // A coil can straighten until its fiber is taut.
        let turn = std::f32::consts::PI * s.curl_diameter * s.curl * (1.0 - 0.5 * s.curl_flatness) / s.curl_pitch;
        let give = 1.0 + ph.bounce * ((1.0 + turn * turn).sqrt() - 1.0).min(1.2) * 0.8;
        let bending = BENDING * 10f32.powf((ph.stiffness - 0.35) * 4.0) * (1.0 - 0.5 * wet);
        let mut link = Vec::with_capacity(rest.len());
        let mut first = Vec::new();
        for line in rest.chunks_exact(per) {
            let mut frame = Quat::from_mat3(&first_frame(line[1] - line[0]));
            first.push(Mat3::from_quat(frame));
            let mut arc = 0.0;
            for i in 0..per {
                let long = if i == 0 { 0.0 } else { line[i].distance(line[i - 1]).max(1e-5) };
                arc += long;
                let next = if i + 1 < per { line[i + 1] - line[i] } else { Vec3::ZERO };
                let bend = frame.conjugate() * next;
                if i > 0 && next != Vec3::ZERO {
                    let z = frame * Vec3::Z;
                    frame = (Quat::from_rotation_arc(z, next.normalize_or(z)) * frame).normalize();
                }
                let away = field.distance(line[i]);
                // Gravity is balanced at rest, which also removes its
                // restoring pull on hanging hair. This puts that part back.
                let hang = (line[i] - line[0]).normalize_or(Vec3::Y).dot(Vec3::NEG_Y).max(0.0);
                let swing = ph.gravity * GRAVITY * hang / arc.max(0.03);
                link.push(Link {
                    long,
                    bend,
                    stiff: bending / next.length().max(0.002).powi(4),
                    hold: 2200.0 * ph.hold.powi(3) + swing,
                    gap: away.min(ph.clearance * 1e-3),
                });
            }
        }
        let mut sim = Self {
            per,
            p: rest.clone(),
            v: vec![Vec3::ZERO; rest.len()],
            rest,
            link,
            first,
            crowd: Vec::new(),
            physics: ph,
            give,
            slack: if give > 1.01 { 1.0 / (3500.0 * (1.1 - ph.bounce)) } else { 0.0 },
            weight: ph.gravity * (1.0 + 0.8 * wet),
            balanced: true,
            time: 0.0,
            at: Placement::REST,
        };
        let grid = Grid::new(&sim.p, &sim.v);
        sim.crowd = sim.p.iter().map(|p| grid.mass(*p)).collect();
        sim
    }

    /// Let hair hang with its full weight instead of keeping its groomed shape
    /// in balance.
    pub fn release(&mut self) {
        self.balanced = false;
    }

    pub fn points(&self) -> &[Vec3] {
        &self.p
    }
    pub fn placement(&self) -> Placement {
        self.at
    }

    /// Fastest point relative to the head, in meters per second.
    pub fn speed(&self) -> f32 {
        self.v.iter().map(|v| v.length_squared()).fold(0.0, f32::max).sqrt()
    }

    /// Continue from another run of the same guides, as when only a setting
    /// changed.
    pub fn resume(&mut self, old: &Self) {
        if old.p.len() == self.p.len() && old.per == self.per {
            self.p.clone_from(&old.p);
            self.v.clone_from(&old.v);
            (self.time, self.at) = (old.time, old.at);
        }
    }

    /// Advance by `dt` seconds while `place` moves the head over time. With
    /// `alone`, everything runs on the calling thread.
    pub fn step(&mut self, dt: f32, place: &dyn Fn(f32) -> Placement, air: Air, field: &Field, alone: bool) {
        // Parts that cannot be split never leave the thread.
        let part = |points: usize| if alone { usize::MAX } else { points };
        let dt = dt.clamp(1e-3, 1.0 / 20.0);
        let h = dt / SUBSTEPS as f32;
        let grid = Grid::new(&self.p, &self.v);
        self.crowding(&grid, dt, part(256));
        let breeze = self.breeze(&grid, air, part(256));
        let weight = GRAVITY * self.weight;
        let carried = if self.balanced { Vec3::NEG_Y } else { Vec3::ZERO };
        let beats: [Beat; SUBSTEPS] = std::array::from_fn(|_| {
            self.time += h;
            let from = std::mem::replace(&mut self.at, place(self.time));
            Beat::new(from, self.at, carried, weight)
        });
        let per = self.per;
        let scene = Scene {
            h,
            field,
            // Hair weighs so little that even still air slows it down.
            calm: (-h * (1.5 + 11.0 * self.physics.damping * self.physics.damping)).exp(),
            still: breeze.is_empty() && beats.iter().all(|b| !b.moves && b.pull == Vec3::ZERO),
            slack: self.slack / (h * h),
            give: self.give,
            beats,
        };
        let (rest, link, first) = (&self.rest, &self.link, &self.first);
        // Guides only meet through the grid, so each one runs all substeps on
        // its own.
        self.p.par_chunks_exact_mut(per).zip(self.v.par_chunks_exact_mut(per)).enumerate().with_min_len(part(8)).for_each(|(k, (p, v))| {
            let span = k * per..(k + 1) * per;
            let wind = breeze.get(span.clone()).unwrap_or_default();
            advance(p, v, &Chain { rest: &rest[span.clone()], link: &link[span], first: first[k], wind }, &scene);
        });
    }

    /// Wind at every point in world space, and how much of it gets through
    /// the hair upwind.
    fn breeze(&self, grid: &Grid, air: Air, part: usize) -> Vec<(Vec3, f32)> {
        if air.speed == 0.0 || self.physics.wind == 0.0 {
            return Vec::new();
        }
        let back = self.at.turn.conjugate();
        let gust = |p: &Vec3| {
            let wind = air.at(self.at.to_world(*p), self.time);
            let ahead = grid.mass(*p - back * wind.normalize_or_zero() * (1.6 * CELL));
            (wind, 1.5 * self.physics.wind / (1.0 + 0.10 * ahead))
        };
        self.p.par_iter().with_min_len(part).map(gust).collect()
    }

    /// Friction and pressure between strands, averaged per cell.
    fn crowding(&mut self, grid: &Grid, dt: f32, part: usize) {
        let (rub, push) = (self.physics.friction, self.physics.body);
        if rub == 0.0 && push == 0.0 {
            return;
        }
        let blend = 1.0 - (-dt * 9.0 * rub).exp();
        let per = self.per;
        self.v.par_iter_mut().zip(&self.p).zip(&self.crowd).enumerate().with_min_len(part).for_each(|(i, ((v, p), rest))| {
            if i % per < 2 {
                return;
            }
            let (mass, slope, mean) = grid.sample(*p);
            *v += (mean - *v) * blend;
            let over = (mass - rest * 1.1) / (rest + 1.0);
            if over > 0.0 {
                *v -= slope.normalize_or_zero() * (over.min(2.0) * 5.0 * push * dt);
            }
        });
    }

    /// Length of every point's neighborhood relative to the groom.
    pub fn stretch(&self) -> Vec<f32> {
        (0..self.p.len())
            .map(|k| {
                let i = (k % self.per).max(1);
                let k = k - k % self.per + i;
                self.p[k].distance(self.p[k - 1]) / self.link[k].long
            })
            .collect()
    }
}

/// What one guide needs during a frame.
struct Chain<'a> {
    rest: &'a [Vec3],
    link: &'a [Link],
    first: Mat3,
    wind: &'a [(Vec3, f32)],
}

/// Head movement during one substep.
struct Beat {
    moves: bool,
    /// Takes a point that stays in the world to its new place relative to the
    /// head.
    turn: Mat3,
    shift: Vec3,
    /// World to head directions.
    back: Mat3,
    /// Gravity that the groomed shape does not already carry.
    pull: Vec3,
}

impl Beat {
    fn new(from: Placement, to: Placement, carried: Vec3, weight: f32) -> Self {
        let back = Mat3::from_quat(to.turn.conjugate());
        let turn = back * Mat3::from_quat(from.turn);
        let shift = PIVOT - turn * PIVOT + back * (from.shift - to.shift);
        Self { moves: from != to, turn, shift, back, pull: (back * Vec3::NEG_Y - carried) * weight }
    }
}

/// What all guides share during a frame.
struct Scene<'a> {
    h: f32,
    field: &'a Field,
    beats: [Beat; SUBSTEPS],
    calm: f32,
    /// Nothing moves the head or the air.
    still: bool,
    slack: f32,
    give: f32,
}

/// Run all substeps of a frame on one guide. Positions are relative to the
/// head; velocities are world velocities along the axes of the head.
fn advance(p: &mut [Vec3], v: &mut [Vec3], c: &Chain, s: &Scene) {
    const N: usize = super::MAX_GUIDE_POINTS;
    let (h, per) = (s.h, p.len());
    if s.still && v.iter().all(|v| v.length_squared() < SLEEP * SLEEP) {
        v.fill(Vec3::ZERO);
        return;
    }
    let (mut before, mut old, mut touch) = ([Vec3::ZERO; N], [Vec3::ZERO; N], [Vec3::ZERO; N]);
    // Where each point last met the distance field, and how far it can go from
    // there without reaching the skin.
    let (mut seen, mut room) = ([Vec3::ZERO; N], [0.0f32; N]);
    for b in &s.beats {
        for i in 2..per {
            before[i] = p[i];
            if b.moves {
                p[i] = b.turn * p[i] + b.shift;
                v[i] = b.turn * v[i];
            }
            let mut a = b.pull;
            if let Some((wind, share)) = c.wind.get(i) {
                let along = (p[i] - p[i - 1]).normalize_or(Vec3::Y);
                let flow = b.back * *wind - v[i];
                let across = flow - along * flow.dot(along);
                a += (across + flow * 0.12) * (across.length() * share);
            }
            v[i] = (v[i] + a * h) * s.calm;
            old[i] = p[i];
            p[i] += v[i] * h;
            let k = c.link[i].hold * h * h;
            p[i] = (p[i] + c.rest[i] * k) / (1.0 + k);
        }
        p[0] = c.rest[0];
        p[1] = c.rest[1];
        bend(p, c.link, c.first, h);
        stretch(p, c.link, s.slack);
        for i in 2..per {
            touch[i] = Vec3::ZERO;
            if p[i].distance_squared(seen[i]) < room[i] * room[i] {
                continue;
            }
            let far = s.field.distance(p[i]);
            // Interpolated distances may change a little faster than positions.
            (seen[i], room[i]) = (p[i], 0.7 * (far - c.link[i].gap).max(0.0));
            if far >= c.link[i].gap {
                continue;
            }
            let n = s.field.sample(p[i]).1;
            touch[i] = n;
            let deep = c.link[i].gap - far;
            p[i] += n * deep;
            let slip = p[i] - before[i];
            let slide = slip - n * slip.dot(n);
            p[i] -= slide * (0.35 * (deep / (slide.length() + 1e-6)).min(1.0));
        }
        limit(p, c.link, s.give);
        for i in 2..per {
            let mut step = p[i] - old[i];
            // Contact carries hair along with the skin but never throws it.
            let skin = (before[i] - old[i]).dot(touch[i]).max(0.0);
            step -= touch[i] * (step.dot(touch[i]) - skin).max(0.0);
            v[i] = (step / h).clamp_length_max(12.0);
        }
    }
}

/// Turn every segment towards its groomed direction, from root to tip.
///
/// The groomed direction is measured from the segment before, so turning one
/// segment pushes back on the other. Leaving that out would let hair speed
/// itself up.
fn bend(p: &mut [Vec3], link: &[Link], first: Mat3, h: f32) {
    let mut frame = Quat::from_mat3(&first);
    let mut z = first.z_axis;
    for i in 1..p.len() - 1 {
        let goal = frame * link[i].bend;
        let miss = p[i + 1] - p[i] - goal;
        let base = p[i] - p[i - 1];
        let long = base.length_squared().max(1e-10);
        let lever = (goal.length_squared() / long).sqrt();
        // The first two points are part of the skin.
        let (free, freer) = (if i < 2 { 0.0 } else { 1.0 }, if i < 3 { 0.0 } else { 1.0 });
        let mass = 1.0 + free * (1.0 + lever).powi(2) + freer * lever * lever;
        let share = miss / (mass + 1.0 / (link[i].stiff * h * h));
        let turn = goal.cross(share).cross(base) / long;
        p[i + 1] -= share;
        p[i] += (share + turn) * free;
        p[i - 1] -= turn * freer;
        let next = (p[i + 1] - p[i]).normalize_or(z);
        frame = (Quat::from_rotation_arc(z, next) * frame).normalize();
        z = next;
    }
}

/// Solve all segment lengths of a chain together (Thomas algorithm).
fn stretch(p: &mut [Vec3], link: &[Link], give: f32) {
    const N: usize = super::MAX_GUIDE_POINTS;
    let n = p.len();
    let (mut dir, mut now, mut c, mut d) = ([Vec3::ZERO; N], [0.0f32; N], [0.0f32; N], [0.0f32; N]);
    for i in 2..n {
        let e = p[i] - p[i - 1];
        now[i] = e.length().max(1e-9);
        dir[i] = e / now[i];
    }
    for i in 2..n {
        let near = if i == 2 { 0.0 } else { 1.0 };
        let below = if i == 2 { 0.0 } else { -dir[i].dot(dir[i - 1]) };
        let diagonal = 1.0 + near + give - below * c[i - 1];
        c[i] = if i + 1 < n { -dir[i].dot(dir[i + 1]) / diagonal } else { 0.0 };
        d[i] = (now[i] - link[i].long - below * d[i - 1]) / diagonal;
    }
    let mut after = 0.0;
    for i in (2..n).rev() {
        let pull = d[i] - c[i] * after;
        after = pull;
        p[i] -= dir[i] * pull;
        if i > 2 {
            p[i - 1] += dir[i] * pull;
        }
    }
}

/// Hard limits on length, root to tip.
fn limit(p: &mut [Vec3], link: &[Link], give: f32) {
    for i in 2..p.len() {
        let e = p[i] - p[i - 1];
        let long = e.length();
        let kept = long.clamp(link[i].long * 0.97, link[i].long * give.max(1.005));
        if long > 1e-9 && kept != long {
            p[i] = p[i - 1] + e * (kept / long);
        }
    }
}

/// Mass and momentum in a hashed grid.
struct Grid {
    mask: usize,
    cell: Vec<(f32, Vec3)>,
}

impl Grid {
    fn new(p: &[Vec3], v: &[Vec3]) -> Self {
        let mask = (p.len() * 4).next_power_of_two() - 1;
        let mut g = Self { mask, cell: vec![(0.0, Vec3::ZERO); mask + 1] };
        for (p, v) in p.iter().zip(v) {
            for (i, w, _) in g.around(*p) {
                g.cell[i].0 += w;
                g.cell[i].1 += *v * w;
            }
        }
        g
    }

    /// The eight cells around a point with their weights and slopes.
    fn around(&self, p: Vec3) -> [(usize, f32, Vec3); 8] {
        let q = p / CELL;
        let c = q.floor();
        let f = q - c;
        std::array::from_fn(|k| {
            let o = [k & 1, k >> 1 & 1, k >> 2];
            let w: [f32; 3] = std::array::from_fn(|a| if o[a] == 1 { f[a] } else { 1.0 - f[a] });
            let s: [f32; 3] = std::array::from_fn(|a| if o[a] == 1 { 1.0 } else { -1.0 });
            let at = |a: usize| (c[a] as i32 + o[a] as i32) as u32;
            let slope = Vec3::new(s[0] * w[1] * w[2], w[0] * s[1] * w[2], w[0] * w[1] * s[2]);
            (hash(at(0), at(1), at(2)) as usize & self.mask, w[0] * w[1] * w[2], slope)
        })
    }

    fn mass(&self, p: Vec3) -> f32 {
        self.around(p).iter().map(|(i, w, _)| self.cell[*i].0 * w).sum()
    }

    fn sample(&self, p: Vec3) -> (f32, Vec3, Vec3) {
        let (mut mass, mut slope, mut flow) = (0.0, Vec3::ZERO, Vec3::ZERO);
        for (i, w, s) in self.around(p) {
            let (m, mv) = self.cell[i];
            mass += m * w;
            slope += s * m;
            flow += mv * w;
        }
        (mass, slope, if mass > 1e-6 { flow / mass } else { Vec3::ZERO })
    }
}

/// How much narrower curls get when their core is stretched: the fiber keeps
/// its length.
pub fn squeeze(group: &Group, stretch: f32) -> f32 {
    let s = &group.shape;
    let turn = std::f32::consts::PI * s.curl_diameter * s.curl / s.curl_pitch;
    if turn < 0.05 {
        return 1.0;
    }
    let taut = 1.0 + turn * turn;
    ((taut - stretch * stretch) / (taut - 1.0)).clamp(0.02, 1.3).sqrt()
}
