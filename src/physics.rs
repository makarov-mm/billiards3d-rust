//! The physics of the balls on the table: sliding and rolling on the cloth with spin, collisions between the
//! balls with throw, cushions struck above the ball's middle, jaws, and pockets. Distances are in metres, the
//! table is the plane y = 0 with its long side along x, and a ball's position is its middle's (x, z).

use std::f64::consts::{PI, SQRT_2};
use std::ops::{Add, Mul, Neg, Sub};
use std::sync::LazyLock;

const GRAVITY: f64 = 9.81;
const STEP: f64 = 0.005; // the longest stretch of motion between looks for contacts

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f64,
    pub z: f64,
}

pub const fn v2(x: f64, z: f64) -> V2 {
    V2 { x, z }
}

impl V2 {
    pub fn dot(self, other: V2) -> f64 {
        self.x * other.x + self.z * other.z
    }

    pub fn cross(self, other: V2) -> f64 {
        self.x * other.z - self.z * other.x
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// At unit length; a vector too short to have a direction points along x.
    pub fn normalized(self) -> V2 {
        let length = self.length();
        if length > 1e-12 { self * (1.0 / length) } else { v2(1.0, 0.0) }
    }

    /// Turned a quarter to the left, as seen from above with x to the right and z toward the viewer.
    pub fn perpendicular(self) -> V2 {
        v2(self.z, -self.x)
    }

    fn flat(self) -> V3 {
        v3(self.x, 0.0, self.z)
    }
}

impl Add for V2 {
    type Output = V2;
    fn add(self, other: V2) -> V2 {
        v2(self.x + other.x, self.z + other.z)
    }
}

impl Sub for V2 {
    type Output = V2;
    fn sub(self, other: V2) -> V2 {
        v2(self.x - other.x, self.z - other.z)
    }
}

impl Neg for V2 {
    type Output = V2;
    fn neg(self) -> V2 {
        v2(-self.x, -self.z)
    }
}

impl Mul<f64> for V2 {
    type Output = V2;
    fn mul(self, scale: f64) -> V2 {
        v2(self.x * scale, self.z * scale)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub fn dot(self, other: V3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: V3) -> V3 {
        v3(self.y * other.z - self.z * other.y, self.z * other.x - self.x * other.z, self.x * other.y - self.y * other.x)
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    fn horizontal(self) -> V2 {
        v2(self.x, self.z)
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, other: V3) -> V3 {
        v3(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for V3 {
    type Output = V3;
    fn sub(self, other: V3) -> V3 {
        v3(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, scale: f64) -> V3 {
        v3(self.x * scale, self.y * scale, self.z * scale)
    }
}

/// A rotation, kept for drawing the balls turning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub w: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Default for Quat {
    fn default() -> Quat {
        Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 }
    }
}

impl Quat {
    /// The rotation by `angle` about the unit `axis`, applied before this one.
    fn turned(self, axis: V3, angle: f64) -> Quat {
        let (s, c) = (angle / 2.0).sin_cos();
        let (d, q) = (Quat { w: c, x: axis.x * s, y: axis.y * s, z: axis.z * s }, self);
        let turned = Quat {
            w: d.w * q.w - d.x * q.x - d.y * q.y - d.z * q.z,
            x: d.w * q.x + d.x * q.w + d.y * q.z - d.z * q.y,
            y: d.w * q.y - d.x * q.z + d.y * q.w + d.z * q.x,
            z: d.w * q.z + d.x * q.y - d.y * q.x + d.z * q.w,
        };
        let norm = (turned.w * turned.w + turned.x * turned.x + turned.y * turned.y + turned.z * turned.z).sqrt();
        Quat { w: turned.w / norm, x: turned.x / norm, y: turned.y / norm, z: turned.z / norm }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Pool,
    Pyramid,
}

#[derive(Clone, Copy, Default)]
pub struct Pocket {
    pub mouth: V2, // the middle of the mouth, between the jaws
    pub axis: V2,  // outward, into the pocket
    pub hole: V2,  // where the balls drop: they fall once their middles are over it
    pub hole_radius: f64,
    pub cup_radius: f64, // of the opening in the rails, for drawing
    pub depth: f64,      // of the pocket below the cloth, for drawing
    pub corner: bool,
}

/// A straight piece of cushion: a ball's middle keeps the contact radius away from it. The normal points into
/// the table.
#[derive(Clone, Copy, Default)]
pub struct Segment {
    pub a: V2,
    pub b: V2,
    pub normal: V2,
}

/// A rounded jaw, where a cushion turns into a pocket.
#[derive(Clone, Copy, Default)]
pub struct Tip {
    pub center: V2,
    pub radius: f64,
}

pub struct TableSpec {
    pub kind: TableKind,
    // Between the noses of the cushions.
    pub length: f64,
    pub width: f64,
    pub ball_radius: f64,
    pub ball_mass: f64,
    pub cushion_height: f64, // the nose above the cloth
    pub contact_radius: f64, // of the ball where it meets a cushion's nose
    // For drawing: the cushions from their noses to the rails, the rails, and the frame below.
    pub cushion_width: f64,
    pub rail_width: f64,
    pub rail_height: f64,

    // The cloth and the balls.
    pub slide_friction: f64,
    pub roll_friction: f64,
    pub spin_deceleration: f64, // of spin about the vertical, rad/s²
    pub ball_restitution: f64,
    pub ball_friction: f64,
    pub cushion_restitution: f64,
    pub cushion_friction: f64,

    pub pockets: [Pocket; 6], // the near side (z > 0) from the left, then the far side
    pub segments: Vec<Segment>,
    pub tips: Vec<Tip>,
}

/// The measures of a kind of pocket.
struct PocketShape {
    mouth: f64,      // between the jaws along the cushion lines
    deviation: f64,  // of a jaw's facing from the line of its cushion, toward the outside
    tip_radius: f64, // the rounding of the jaw
    facing: f64,     // the length of the facing
    shelf: f64,      // from the mouth to the edge of the hole
    hole: f64,
    cup: f64,
    depth: f64,
}

impl TableSpec {
    /// The table of a kind; there is one of each.
    pub fn of(kind: TableKind) -> &'static TableSpec {
        static TABLES: LazyLock<[TableSpec; 2]> = LazyLock::new(|| [TableSpec::new(TableKind::Pool), TableSpec::new(TableKind::Pyramid)]);
        &TABLES[kind as usize]
    }

    pub fn head_string(&self) -> f64 {
        -self.length / 4.0
    }

    pub fn foot_spot(&self) -> V2 {
        v2(self.length / 4.0, 0.0)
    }

    /// A jaw: its rounded tip on a cushion's line at `tip`, the cushion running toward the pocket along `along`,
    /// the outside of the table in direction `out`.
    fn add_jaw(&mut self, tip: V2, along: V2, out: V2, shape: &PocketShape) {
        let (s, c) = shape.deviation.sin_cos();
        let center = tip + out * shape.tip_radius;
        let facing = along * c + out * s;
        let throat = along * s - out * c; // the facing's normal, toward the pocket's throat
        let start = center + throat * shape.tip_radius;
        self.tips.push(Tip { center, radius: shape.tip_radius });
        self.segments.push(Segment { a: start, b: start + facing * shape.facing, normal: throat });
    }

    fn new(kind: TableKind) -> TableSpec {
        // A nine-foot pool table with balls of 2¼ inches.
        let mut table = TableSpec {
            kind,
            length: 2.54,
            width: 1.27,
            ball_radius: 0.028575,
            ball_mass: 0.17,
            cushion_height: 0.0,
            contact_radius: 0.0,
            cushion_width: 0.05,
            rail_width: 0.13,
            rail_height: 0.045,
            slide_friction: 0.2,
            roll_friction: 0.01,
            spin_deceleration: 10.0,
            ball_restitution: 0.95,
            ball_friction: 0.06,
            cushion_restitution: 0.85,
            cushion_friction: 0.18,
            pockets: [Pocket::default(); 6],
            segments: Vec::new(),
            tips: Vec::new(),
        };
        let degrees = PI / 180.0;
        let mut corner =
            PocketShape { mouth: 0.1143, deviation: 38.0 * degrees, tip_radius: 0.006, facing: 0.08, shelf: 0.03, hole: 0.0585, cup: 0.072, depth: 0.115 };
        let mut middle =
            PocketShape { mouth: 0.13, deviation: 76.0 * degrees, tip_radius: 0.006, facing: 0.045, shelf: 0.012, hole: 0.062, cup: 0.074, depth: 0.115 };
        if kind == TableKind::Pyramid {
            // A twelve-foot Russian table: bigger balls, rounded jaws and pockets barely wider than a ball.
            table.length = 3.569;
            table.width = 1.778;
            table.ball_radius = 0.034;
            table.ball_mass = 0.28;
            table.cushion_width = 0.055;
            table.rail_width = 0.15;
            table.rail_height = 0.054;
            table.roll_friction = 0.012;
            table.spin_deceleration = 8.0;
            table.cushion_restitution = 0.8;
            table.cushion_friction = 0.2;
            corner =
                PocketShape { mouth: 0.104, deviation: 44.0 * degrees, tip_radius: 0.012, facing: 0.06, shelf: 0.018, hole: 0.05, cup: 0.062, depth: 0.13 };
            middle =
                PocketShape { mouth: 0.112, deviation: 80.0 * degrees, tip_radius: 0.012, facing: 0.04, shelf: 0.006, hole: 0.052, cup: 0.064, depth: 0.13 };
        }
        let radius = table.ball_radius;
        table.cushion_height = 0.635 * 2.0 * radius;
        let lift = (table.cushion_height - radius) / radius;
        table.contact_radius = radius * (1.0 - lift * lift).sqrt();

        let (half_length, half_width) = (table.length / 2.0, table.width / 2.0);
        let cut = corner.mouth / SQRT_2; // from a corner to the jaws beside it
        let mut index = 0;
        for sz in [1.0, -1.0] {
            for sx in [-1.0, 0.0, 1.0] {
                let (shape, mouth, axis) = if sx != 0.0 {
                    let corner_point = v2(sx * half_length, sz * half_width);
                    let (on_long, on_short) = (corner_point - v2(sx * cut, 0.0), corner_point - v2(0.0, sz * cut));
                    table.add_jaw(on_long, v2(sx, 0.0), v2(0.0, sz), &corner);
                    table.add_jaw(on_short, v2(0.0, sz), v2(sx, 0.0), &corner);
                    (&corner, (on_long + on_short) * 0.5, v2(sx, sz).normalized())
                } else {
                    let (left, right) = (v2(-middle.mouth / 2.0, sz * half_width), v2(middle.mouth / 2.0, sz * half_width));
                    table.add_jaw(left, v2(1.0, 0.0), v2(0.0, sz), &middle);
                    table.add_jaw(right, v2(-1.0, 0.0), v2(0.0, sz), &middle);
                    (&middle, v2(0.0, sz * half_width), v2(0.0, sz))
                };
                table.pockets[index] = Pocket {
                    mouth,
                    axis,
                    hole: mouth + axis * (shape.shelf + shape.hole),
                    hole_radius: shape.hole,
                    cup_radius: shape.cup,
                    depth: shape.depth,
                    corner: sx != 0.0,
                };
                index += 1;
            }
        }
        // The noses of the cushions between the jaws.
        for sz in [1.0, -1.0] {
            let (normal, z) = (v2(0.0, -sz), sz * half_width);
            table.segments.push(Segment { a: v2(-half_length + cut, z), b: v2(-middle.mouth / 2.0, z), normal });
            table.segments.push(Segment { a: v2(middle.mouth / 2.0, z), b: v2(half_length - cut, z), normal });
        }
        for sx in [1.0, -1.0] {
            table.segments.push(Segment { a: v2(sx * half_length, -half_width + cut), b: v2(sx * half_length, half_width - cut), normal: v2(-sx, 0.0) });
        }
        table
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ball {
    pub p: V2,
    pub v: V2,
    pub w: V3, // angular velocity
    pub q: Quat,
    pub on_table: bool,
    pub pocket: Option<usize>, // the one it dropped into
}

impl Default for Ball {
    fn default() -> Ball {
        Ball { p: V2::default(), v: V2::default(), w: V3::default(), q: Quat::default(), on_table: true, pocket: None }
    }
}

/// What a ball met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Ball(usize), // the other ball
    Cushion,
    Pocket(usize), // the pocket it dropped into
}

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub kind: EventKind,
    pub ball: usize,
    pub speed: f64, // of the impact
    pub time: f64,
}

pub const MAX_BALLS: usize = 16;

/// The next thing to happen to a ball: it meets another ball, a piece of cushion, a jaw or a pocket's hole.
#[derive(Clone, Copy)]
enum Contact {
    Ball(usize),
    Segment(usize),
    Tip(usize),
    Pocket(usize),
}

/// The first contact found so far: when, which ball, and what it meets.
struct First {
    time: f64,
    contact: Option<(usize, Contact)>,
}

impl First {
    fn consider(&mut self, time: Option<f64>, ball: usize, contact: Contact) {
        if let Some(time) = time.filter(|time| *time < self.time) {
            *self = First { time, contact: Some((ball, contact)) };
        }
    }
}

/// The time a point moving from `d` (relative) with velocity `w` first comes within `radius`, if it is approaching.
fn meeting_time(d: V2, w: V2, radius: f64) -> Option<f64> {
    let b = d.dot(w);
    if b >= 0.0 {
        return None;
    }
    let c = d.dot(d) - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let a = w.dot(w);
    let discriminant = b * b - a * c;
    (discriminant >= 0.0).then(|| (-b - discriminant.sqrt()) / a)
}

#[derive(Clone)]
pub struct Simulation {
    table: &'static TableSpec,
    pub balls: [Ball; MAX_BALLS],
    pub count: usize,
    pub time: f64,
    pub turn_balls: bool, // keep the orientations up to date, for drawing
}

impl Simulation {
    pub fn new(table: &'static TableSpec) -> Simulation {
        Simulation { table, balls: [Ball::default(); MAX_BALLS], count: 0, time: 0.0, turn_balls: true }
    }

    pub fn table(&self) -> &'static TableSpec {
        self.table
    }

    /// The balls in play, on the table or not.
    pub fn in_play(&self) -> &[Ball] {
        &self.balls[..self.count]
    }

    fn ball_moving(&self, ball: &Ball) -> bool {
        if !ball.on_table {
            return false;
        }
        let radius = self.table.ball_radius;
        let slip = v2(ball.v.x + radius * ball.w.z, ball.v.z - radius * ball.w.x);
        ball.v.dot(ball.v) > 1e-18 || slip.dot(slip) > 1e-12
    }

    pub fn moving(&self) -> bool {
        self.in_play().iter().any(|ball| self.ball_moving(ball))
    }

    /// Sliding, the friction of the cloth turns the slip of the contact point into rolling; rolling, the ball slows
    /// gently to a stop. Each stage has constant accelerations, so it is followed exactly.
    fn move_ball(&self, ball: &mut Ball, mut t: f64) {
        let table = self.table;
        let radius = table.ball_radius;
        while t > 1e-12 {
            let slip = v2(ball.v.x + radius * ball.w.z, ball.v.z - radius * ball.w.x);
            let (slip_speed, speed) = (slip.length(), ball.v.length());
            let before = ball.w;
            let mut h = t;
            let mut still = false;
            if slip_speed > 1e-6 {
                let direction = slip * (1.0 / slip_speed);
                let to_roll = slip_speed / (3.5 * table.slide_friction * GRAVITY);
                h = t.min(to_roll);
                let acceleration = direction * (-table.slide_friction * GRAVITY);
                let angular = 2.5 * table.slide_friction * GRAVITY / radius;
                ball.p = ball.p + ball.v * h + acceleration * (0.5 * h * h);
                ball.v = ball.v + acceleration * h;
                ball.w.x += angular * direction.z * h;
                ball.w.z -= angular * direction.x * h;
                if h >= to_roll {
                    ball.w.x = ball.v.z / radius;
                    ball.w.z = -ball.v.x / radius;
                }
            } else if speed > 1e-9 {
                let direction = ball.v * (1.0 / speed);
                let to_stop = speed / (table.roll_friction * GRAVITY);
                h = t.min(to_stop);
                let acceleration = direction * (-table.roll_friction * GRAVITY);
                ball.p = ball.p + ball.v * h + acceleration * (0.5 * h * h);
                ball.v = if h >= to_stop { V2::default() } else { ball.v + acceleration * h };
                ball.w.x = ball.v.z / radius;
                ball.w.z = -ball.v.x / radius;
            } else {
                ball.v = V2::default();
                ball.w.x = 0.0;
                ball.w.z = 0.0;
                still = true;
            }
            // Spin about the vertical wears away on its own.
            let wear = table.spin_deceleration * h;
            ball.w.y = if ball.w.y.abs() <= wear { 0.0 } else { ball.w.y - wear.copysign(ball.w.y) };
            if self.turn_balls {
                let mean = (before + ball.w) * 0.5;
                let rate = mean.length();
                if rate > 1e-9 {
                    ball.q = ball.q.turned(mean * (1.0 / rate), rate * h);
                }
            }
            t -= h;
            if still {
                break;
            }
        }
    }

    fn move_all(&mut self, t: f64) {
        for index in 0..self.count {
            if self.balls[index].on_table {
                let mut ball = self.balls[index];
                self.move_ball(&mut ball, t);
                self.balls[index] = ball;
            }
        }
    }

    /// The first contact within `horizon`, each ball taken to move in a straight line meanwhile: over a few
    /// milliseconds the curve of its slowing is far smaller than anything that matters.
    fn find_contact(&self, horizon: f64) -> First {
        let table = self.table;
        let (radius, reach) = (table.ball_radius, table.contact_radius);
        let mut first = First { time: horizon, contact: None };
        for (i, ball) in self.in_play().iter().enumerate() {
            if !self.ball_moving(ball) {
                continue;
            }
            for (j, other) in self.in_play().iter().enumerate() {
                // A pair of moving balls is looked at once, from the lower of the two.
                if j != i && other.on_table && !(j < i && self.ball_moving(other)) {
                    first.consider(meeting_time(other.p - ball.p, other.v - ball.v, 2.0 * radius), i, Contact::Ball(j));
                }
            }
            for (k, segment) in table.segments.iter().enumerate() {
                let approach = ball.v.dot(segment.normal);
                if approach >= 0.0 {
                    continue;
                }
                let distance = (ball.p - segment.a).dot(segment.normal);
                if distance < reach * 0.5 {
                    continue; // behind it, or long past
                }
                let t = ((reach - distance) / approach).max(0.0);
                if t >= first.time {
                    continue;
                }
                let along = segment.b - segment.a;
                let position = (ball.p + ball.v * t - segment.a).dot(along) / along.dot(along);
                if (0.0..=1.0).contains(&position) {
                    first.consider(Some(t), i, Contact::Segment(k));
                }
            }
            for (k, tip) in table.tips.iter().enumerate() {
                first.consider(meeting_time(tip.center - ball.p, -ball.v, reach + tip.radius), i, Contact::Tip(k));
            }
            for (k, pocket) in table.pockets.iter().enumerate() {
                first.consider(meeting_time(pocket.hole - ball.p, -ball.v, pocket.hole_radius), i, Contact::Pocket(k));
            }
        }
        first
    }

    /// Two balls meet: the push along the line of their middles, and the friction between their surfaces, which
    /// throws the one struck off that line and passes on some spin.
    fn collide(&mut self, i: usize, j: usize, events: Option<&mut Vec<Event>>) {
        let table = self.table;
        let radius = table.ball_radius;
        let (mut a, mut b) = (self.balls[i], self.balls[j]);
        let n = (b.p - a.p).normalized();
        let approach = (a.v - b.v).dot(n);
        if approach <= 0.0 {
            return;
        }
        // Exactly touching, should rounding have let them overlap.
        let overlap = 2.0 * radius - (b.p - a.p).length();
        if overlap > 0.0 {
            a.p = a.p - n * (overlap / 2.0);
            b.p = b.p + n * (overlap / 2.0);
        }
        let n3 = n.flat();
        let slip = (a.v.flat() + a.w.cross(n3 * radius)) - (b.v.flat() + b.w.cross(n3 * -radius));
        let tangential = slip - n3 * slip.dot(n3);
        let impulse = (1.0 + table.ball_restitution) / 2.0 * approach;
        a.v = a.v - n * impulse;
        b.v = b.v + n * impulse;
        let slip_speed = tangential.length();
        if slip_speed > 1e-9 {
            let friction = (table.ball_friction * impulse).min(slip_speed / 7.0);
            let along = tangential * (friction / slip_speed);
            a.v = a.v - along.horizontal();
            b.v = b.v + along.horizontal();
            let turn = 2.5 / (radius * radius);
            a.w = a.w + (n3 * radius).cross(along * -1.0) * turn;
            b.w = b.w + (n3 * -radius).cross(along) * turn;
        }
        (self.balls[i], self.balls[j]) = (a, b);
        if let Some(events) = events {
            events.push(Event { kind: EventKind::Ball(j), ball: i, speed: approach, time: self.time });
        }
    }

    /// A ball meets a cushion's nose a little above its middle: the cushion pushes it back toward the cloth, and
    /// its friction acts on the ball's slip there, so that spin changes the angle it comes off at.
    fn bounce(&mut self, i: usize, normal: V2, events: Option<&mut Vec<Event>>) {
        let table = self.table;
        let radius = table.ball_radius;
        let ball = &mut self.balls[i];
        let approach = -ball.v.dot(normal);
        if approach <= 0.0 {
            return;
        }
        let lift = (table.cushion_height - radius) / radius;
        let level = (1.0 - lift * lift).sqrt();
        let n3 = normal.flat();
        let to_contact = n3 * (-radius * level) + v3(0.0, radius * lift, 0.0);
        let inward = n3 * level + v3(0.0, -lift, 0.0); // from the cushion into the ball
        let restitution = (table.cushion_restitution - 0.025 * approach).clamp(0.62, table.cushion_restitution);
        let push = (1.0 + restitution) * approach / level;
        let slip = ball.v.flat() + ball.w.cross(to_contact);
        let tangential = slip - inward * slip.dot(inward);
        let mut impulse = inward * push;
        let slip_speed = tangential.length();
        if slip_speed > 1e-9 {
            let friction = (table.cushion_friction * push).min(slip_speed * 2.0 / 7.0);
            let along = tangential * (-friction / slip_speed);
            impulse = impulse + along;
            ball.w = ball.w + to_contact.cross(along) * (2.5 / (radius * radius));
        }
        ball.v = ball.v + impulse.horizontal();
        // Never back into the cushion, whatever the friction did.
        let away = ball.v.dot(normal);
        if away < 0.0 {
            ball.v = ball.v - normal * away;
        }
        if let Some(events) = events {
            events.push(Event { kind: EventKind::Cushion, ball: i, speed: approach, time: self.time });
        }
    }

    fn drop_ball(&mut self, i: usize, pocket: usize, events: Option<&mut Vec<Event>>) {
        let ball = &mut self.balls[i];
        ball.on_table = false;
        ball.pocket = Some(pocket);
        if let Some(events) = events {
            events.push(Event { kind: EventKind::Pocket(pocket), ball: i, speed: ball.v.length(), time: self.time });
        }
    }

    /// Moves the balls on by `seconds`, noting what happens.
    pub fn advance(&mut self, seconds: f64, mut events: Option<&mut Vec<Event>>) {
        let table = self.table;
        let mut remaining = seconds;
        let mut guard = 0;
        while remaining > 1e-12 && self.moving() {
            let mut h = remaining.min(STEP);
            while h > 1e-12 {
                let first = self.find_contact(h);
                let t = first.time;
                self.move_all(t);
                self.time += t;
                remaining -= t;
                h -= t;
                let Some((ball, contact)) = first.contact else { continue };
                let events = events.as_deref_mut();
                match contact {
                    Contact::Ball(other) => self.collide(ball, other, events),
                    Contact::Segment(segment) => self.bounce(ball, table.segments[segment].normal, events),
                    Contact::Tip(tip) => self.bounce(ball, (self.balls[ball].p - table.tips[tip].center).normalized(), events),
                    Contact::Pocket(pocket) => self.drop_ball(ball, pocket, events),
                }
                // A pile of contacts at one instant is worked through one by one; a runaway is cut short.
                guard += 1;
                if guard > 2000 {
                    self.move_all(h);
                    self.time += h;
                    remaining -= h;
                    h = 0.0;
                }
            }
        }
        if !self.moving() {
            for ball in self.balls[..self.count].iter_mut().filter(|ball| ball.on_table) {
                ball.w = V3::default();
            }
        }
    }

    /// Until every ball lies still, or the limit of seconds.
    pub fn run(&mut self, mut events: Option<&mut Vec<Event>>, limit: f64) {
        let end = self.time + limit;
        while self.moving() && self.time < end {
            self.advance(0.5, events.as_deref_mut());
        }
    }

    /// A cue strikes `ball` along `direction` at `speed` (of the ball, m/s), `side` to the right of the middle
    /// and `vertical` above it, both as fractions of the radius.
    pub fn strike(&mut self, ball: usize, direction: V2, speed: f64, side: f64, vertical: f64) {
        let radius = self.table.ball_radius;
        let d = direction.normalized();
        let d3 = d.flat();
        let right = d3.cross(v3(0.0, 1.0, 0.0));
        // The cue's push along d at the point struck, ω = r × J / I with I = 2/5 m R²: above the middle, topspin;
        // to the right of it, spin to the right.
        let struck = right * (side * radius) + v3(0.0, vertical * radius, 0.0);
        let ball = &mut self.balls[ball];
        ball.v = d * speed;
        ball.w = struck.cross(d3) * (2.5 * speed / (radius * radius));
    }

    /// Inside the cushions, as far as a ball can go.
    pub fn on_cloth(&self, p: V2) -> bool {
        let table = self.table;
        let radius = table.ball_radius;
        let inside = p.x.abs() <= table.length / 2.0 - radius && p.z.abs() <= table.width / 2.0 - radius;
        inside && table.pockets.iter().all(|pocket| (p - pocket.hole).length() >= pocket.hole_radius + radius)
    }

    /// A ball placed at `p` would touch no other, but for the ball `except`, and stay on the cloth.
    pub fn free_spot(&self, p: V2, except: Option<usize>) -> bool {
        let reach = 2.0 * self.table.ball_radius + 1e-4;
        let clear = |(index, ball): (usize, &Ball)| Some(index) == except || !ball.on_table || (ball.p - p).length() >= reach;
        self.on_cloth(p) && self.in_play().iter().enumerate().all(clear)
    }
}
