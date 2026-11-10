//! A stroke of the cue, and how it plays out on a copy of the table.

use crate::physics::{Ball, Event, Simulation, TableKind, V2, v2};

/// A stroke: which ball the cue strikes, where to, how hard, and where on the ball; first putting the ball down
/// when it is in hand, and calling a pocket for the eight.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub struck: usize,
    pub direction: V2,
    pub speed: f64,                   // of the struck ball, m/s
    pub side: f64,                    // right of the middle, as a fraction of the radius
    pub vertical: f64,                // above the middle
    pub called_pocket: Option<usize>, // for the eight
    pub place: Option<V2>,            // where the ball in hand is put down first
}

impl Default for Shot {
    fn default() -> Shot {
        Shot { struck: 0, direction: v2(1.0, 0.0), speed: 1.0, side: 0.0, vertical: 0.0, called_pocket: None, place: None }
    }
}

/// The fastest a cue sends a ball on each table.
pub fn max_speed(kind: TableKind) -> f64 {
    match kind {
        TableKind::Pool => 8.5,
        TableKind::Pyramid => 7.5,
    }
}

impl Simulation {
    /// The cue strikes as the shot says.
    pub fn shoot(&mut self, shot: &Shot) {
        self.strike(shot.struck, shot.direction, shot.speed, shot.side, shot.vertical);
    }
}

/// Plays a stroke out on a copy of the table: the events and where the balls stop.
pub fn play(position: &Simulation, shot: &Shot, events: Option<&mut Vec<Event>>) -> Simulation {
    let mut sim = position.clone();
    sim.turn_balls = false;
    sim.time = 0.0;
    if let Some(p) = shot.place {
        sim.balls[shot.struck] = Ball { p, ..Ball::default() };
    }
    sim.shoot(shot);
    sim.run(events, 40.0);
    sim
}
