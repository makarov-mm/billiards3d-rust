//! How the balls are shown: on the cloth where the simulation has them, dropping into the pockets and lying there
//! in a heap, and fading in when they are set back on the table or racked.

use crate::math::{Mat4, PI, Vec3, smooth_step, vec3};
use crate::physics::{MAX_BALLS, Quat, Simulation, TableKind, TableSpec};
use crate::renderer::BallDraw;

const GRAVITY: f32 = 9.81;
const FALL_TIME: f32 = 0.55;
const APPEAR_TIME: f32 = 0.35;

/// How the balls lie in a pocket: so many round a ring, layer on layer.
struct Ring {
    count: usize,
    radius: f32,
    rise: f32, // from one layer to the next
}

/// How the balls lie in a cup of the given radius: as many round a ring as fit, the next layer in the gaps.
fn ring_for(cup: f32, ball: f32) -> Ring {
    let radius = (cup - ball - 0.002).max(0.0);
    if radius < ball * 1.02 {
        // One at a time, leaning to alternate sides.
        let lean = radius.min(0.8 * ball);
        return Ring { count: 1, radius: lean, rise: (4.0 * ball * ball - 4.0 * lean * lean).max(0.0).sqrt() };
    }
    let count = ((PI / (ball / radius).min(1.0).asin()) as usize).clamp(1, 5);
    let gap = 2.0 * radius * (PI / (2 * count) as f32).sin();
    Ring { count, radius, rise: (4.0 * ball * ball - gap * gap).max(0.0).sqrt() }
}

/// A ball of a radius at a place, turned as the rotation says.
pub fn ball_matrix(position: Vec3, q: &Quat, radius: f32) -> Mat4 {
    let (w, x, y, z) = (q.w as f32, q.x as f32, q.y as f32, q.z as f32);
    let mut m = Mat4::IDENTITY;
    m.set(0, 0, (1.0 - 2.0 * (y * y + z * z)) * radius);
    m.set(0, 1, 2.0 * (x * y - w * z) * radius);
    m.set(0, 2, 2.0 * (x * z + w * y) * radius);
    m.set(1, 0, 2.0 * (x * y + w * z) * radius);
    m.set(1, 1, (1.0 - 2.0 * (x * x + z * z)) * radius);
    m.set(1, 2, 2.0 * (y * z - w * x) * radius);
    m.set(2, 0, 2.0 * (x * z - w * y) * radius);
    m.set(2, 1, 2.0 * (y * z + w * x) * radius);
    m.set(2, 2, (1.0 - 2.0 * (x * x + y * y)) * radius);
    m.set(0, 3, position.x);
    m.set(1, 3, position.y);
    m.set(2, 3, position.z);
    m
}

#[derive(Clone, Copy)]
struct Visual {
    resting: Option<(usize, usize)>, // the pocket it dropped into, and its place among the balls there
    fall: f32,                       // seconds since it dropped
    from: Vec3,                      // where it dropped
    velocity: Vec3,                  // as it dropped
    appear: f32,                     // fading in, 0 to 1; below 0 waiting to
}

impl Default for Visual {
    fn default() -> Visual {
        Visual { resting: None, fall: 10.0, from: Vec3::ZERO, velocity: Vec3::ZERO, appear: 1.0 }
    }
}

pub struct TableView {
    table: &'static TableSpec,
    visuals: [Visual; MAX_BALLS],
}

impl TableView {
    pub fn new(table: &'static TableSpec) -> TableView {
        TableView { table, visuals: [Visual::default(); MAX_BALLS] }
    }

    fn ball_radius(&self) -> f32 {
        self.table.ball_radius as f32
    }

    /// The middle of a pocket's hole at the height of the cloth, and its ring of balls.
    fn pocket(&self, pocket: usize) -> (Vec3, Ring) {
        let shape = &self.table.pockets[pocket];
        (vec3(shape.hole.x as f32, 0.0, shape.hole.z as f32), ring_for(shape.cup_radius as f32, self.ball_radius()))
    }

    /// The height of the middle of a ball lying on the bottom of a pocket.
    fn bottom(&self, pocket: usize) -> f32 {
        -(self.table.pockets[pocket].depth as f32) + self.ball_radius()
    }

    /// How many balls a pocket shows: those of the layers that stay below the cloth.
    fn capacity(&self, pocket: usize) -> usize {
        let (_, ring) = self.pocket(pocket);
        let below = |layers: usize| self.bottom(pocket) + layers as f32 * ring.rise + self.ball_radius() < -0.004;
        (0..6).find(|layers| !below(*layers)).unwrap_or(6).max(1) * ring.count
    }

    /// Where the `slot`-th ball lies in a pocket: in layers of a ring at the bottom, the deeper ones first. Past
    /// the pocket's room, out of sight below.
    fn slot_position(&self, pocket: usize, slot: usize) -> Vec3 {
        let (hole, ring) = self.pocket(pocket);
        let bottom = self.bottom(pocket);
        if slot >= self.capacity(pocket) {
            return hole + vec3(0.0, bottom - 3.0 * self.ball_radius(), 0.0); // gone deeper, out of sight
        }
        let (layer, index) = (slot / ring.count, slot % ring.count);
        let odd = (layer % 2) as f32;
        // The ring turned half a gap on each layer, and toward the table's middle at the start, so the first ball
        // is the one best seen.
        let axis = self.table.pockets[pocket].axis;
        let start = (-axis.z as f32).atan2(-axis.x as f32);
        let angle = start + (index as f32 + 0.5 * odd) * 2.0 * PI / ring.count as f32 + if ring.count == 1 { PI * odd } else { 0.0 };
        hole + vec3(angle.cos() * ring.radius, bottom + layer as f32 * ring.rise, angle.sin() * ring.radius)
    }

    /// A ball comes to lie in a pocket, in the first place free there.
    fn land(&mut self, ball: usize, pocket: usize) {
        let taken = |slot: &usize| self.visuals.iter().any(|visual| visual.resting == Some((pocket, *slot)));
        let slot = (0..).find(|slot| !taken(slot)).unwrap_or(0);
        self.visuals[ball].resting = Some((pocket, slot));
    }

    /// The balls of a table as they are, without animation: those pocketed lie in their pockets. Racked balls
    /// drop in one by one.
    pub fn reset(&mut self, sim: &Simulation, rack: bool) {
        self.table = sim.table();
        self.visuals = [Visual::default(); MAX_BALLS];
        for (index, ball) in sim.in_play().iter().enumerate() {
            if let Some(pocket) = ball.pocket.filter(|_| !ball.on_table) {
                self.land(index, pocket);
            }
            if rack {
                self.visuals[index].appear = -0.035 * index as f32;
            }
        }
    }

    /// Follows the simulation: balls just pocketed start to drop, balls back on the table fade in.
    pub fn update(&mut self, sim: &Simulation, seconds: f32) {
        for (index, ball) in sim.in_play().iter().enumerate() {
            match (ball.on_table, self.visuals[index].resting, ball.pocket) {
                // Back on the table.
                (true, Some(_), _) => {
                    self.visuals[index].resting = None;
                    self.visuals[index].appear = 0.0;
                }
                (false, None, Some(pocket)) => {
                    self.land(index, pocket);
                    let visual = &mut self.visuals[index];
                    visual.fall = 0.0;
                    visual.from = vec3(ball.p.x as f32, self.table.ball_radius as f32, ball.p.z as f32);
                    visual.velocity = vec3(ball.v.x as f32, 0.0, ball.v.z as f32);
                }
                _ => {}
            }
            let visual = &mut self.visuals[index];
            visual.fall += seconds;
            visual.appear = (visual.appear + seconds / APPEAR_TIME).min(1.0);
        }
    }

    pub fn animating(&self) -> bool {
        self.visuals.iter().any(|visual| (visual.resting.is_some() && visual.fall < FALL_TIME) || visual.appear < 1.0)
    }

    /// The middle of a ball as drawn.
    pub fn position(&self, sim: &Simulation, ball: usize) -> Vec3 {
        let (on_table, visual) = (sim.balls[ball].on_table, &self.visuals[ball]);
        let radius = self.ball_radius();
        let Some((pocket, slot)) = visual.resting.filter(|_| !on_table) else {
            // Set down from a little above as it fades in.
            let settle = 1.0 - smooth_step(0.0, 1.0, visual.appear.max(0.0));
            let p = sim.balls[ball].p;
            return vec3(p.x as f32, radius + settle * 1.5 * radius, p.z as f32);
        };
        let rest = self.slot_position(pocket, slot);
        if visual.fall >= FALL_TIME {
            return rest;
        }
        // It drops over the hole, carried on a little by its speed, and comes to rest in its place.
        let t = visual.fall;
        let (hole, _) = self.pocket(pocket);
        let mut carried = visual.from + visual.velocity * t.min(0.05);
        let offset = vec3(carried.x - hole.x, 0.0, carried.z - hole.z);
        let room = self.table.pockets[pocket].cup_radius as f32 - radius;
        if offset.length() > room {
            carried = hole + offset * (room / offset.length());
        }
        let mut p = carried.lerp(rest, smooth_step(0.0, 1.0, t / (FALL_TIME * 0.75)));
        let landing = (2.0 * (radius - rest.y).max(0.0) / GRAVITY).sqrt();
        p.y = if t < landing {
            rest.y.max(radius - 0.5 * GRAVITY * t * t)
        } else {
            // A little bounce where it lands.
            let after = t - landing;
            rest.y + 0.25 * radius * (after * 26.0).sin().abs() * (-after * 14.0).exp()
        };
        p
    }

    pub fn visible(&self, sim: &Simulation, ball: usize) -> bool {
        let visual = &self.visuals[ball];
        match visual.resting {
            _ if sim.balls[ball].on_table => visual.appear > 0.0,
            Some((pocket, slot)) => slot < self.capacity(pocket) || visual.fall < FALL_TIME,
            None => false,
        }
    }

    /// Adds the balls to draw, each with its glow at the rim.
    pub fn add_balls(&self, sim: &Simulation, highlight: &[f32; MAX_BALLS], balls: &mut Vec<BallDraw>) {
        let radius = self.ball_radius();
        let russian = self.table.kind == TableKind::Pyramid;
        for (index, ball) in sim.in_play().iter().enumerate().filter(|(index, _)| self.visible(sim, *index)) {
            let position = self.position(sim, index);
            let opacity = if ball.on_table { smooth_step(0.0, 1.0, self.visuals[index].appear.max(0.0)) } else { 1.0 };
            // What it stands on: the cloth, or the bottom of the pocket or the balls below it.
            let ground = if ball.on_table { 0.0 } else { (position.y - radius).min(0.0) };
            if opacity > 0.01 {
                balls.push(BallDraw { model: ball_matrix(position, &ball.q, radius), number: index, russian, opacity, highlight: highlight[index], ground });
            }
        }
    }
}
