//! Where a stroke would send the balls, for the lines of the aim: the struck ball's path to the first ball it
//! meets, and how both go on from there. Found by playing the stroke out on a copy of the table.

use crate::physics::{Ball, Event, EventKind, Simulation, TableSpec, V2};
use crate::shot::Shot;

const STEP: f64 = 0.005;

#[derive(Clone, Debug, Default)]
pub struct Prediction {
    pub path: Vec<V2>,                // the struck ball, up to the first ball it meets, where it stops or where it drops
    pub hit: Option<usize>,           // the first ball it meets
    pub contact: V2,                  // the struck ball's middle as it meets it: the ghost ball
    pub after: Vec<V2>,               // the struck ball after that, as far as `reach_after`
    pub object: Vec<V2>,              // the ball met, as far as `reach_object` or its first cushion
    pub object_pocket: Option<usize>, // the pocket the ball met drops into, before it touches anything else
    pub struck_pocket: Option<usize>, // the pocket the struck ball drops into before it meets a ball
}

/// Leaves out the points that lie within `tolerance` of the straight way between their neighbours.
fn simplify(points: &[V2], tolerance: f64) -> Vec<V2> {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return Vec::new() };
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut result = vec![*first];
    let mut anchor = 0;
    for i in 2..points.len() {
        // Does the chord from the anchor to i pass near every point between? Its ends are where it stops: a ball
        // sent square at a cushion comes back along its own line, and the point where it turned is kept.
        let a = points[anchor];
        let chord = points[i] - a;
        let squared = chord.dot(chord);
        let off = |point: &V2| {
            let along = if squared > 1e-18 { ((*point - a).dot(chord) / squared).clamp(0.0, 1.0) } else { 0.0 };
            (*point - (a + chord * along)).length()
        };
        if !points[anchor + 1..i].iter().all(|point| off(point) < tolerance) {
            result.push(points[i - 1]);
            anchor = i - 1;
        }
    }
    result.push(*last);
    result
}

fn path_length(points: &[V2]) -> f64 {
    points.windows(2).map(|pair| (pair[1] - pair[0]).length()).sum()
}

/// Cuts a path off once it is `reach` long.
fn clip(points: &mut Vec<V2>, reach: f64) {
    let mut length = 0.0;
    for i in 1..points.len() {
        let segment = (points[i] - points[i - 1]).length();
        if length + segment >= reach {
            let t = if segment > 1e-12 { (reach - length) / segment } else { 0.0 };
            points[i] = points[i - 1] + (points[i] - points[i - 1]) * t;
            points.truncate(i + 1);
            return;
        }
        length += segment;
    }
}

/// Where a ball was at an event in the step just taken, from where it is now and how it moves since.
fn back_to(ball: &Ball, now: f64, time: f64) -> V2 {
    if ball.on_table { ball.p - ball.v * (now - time) } else { ball.p }
}

/// Whether an event is something that happened to a ball: it met another, a cushion or a pocket, or was met.
fn concerns(event: &Event, ball: usize) -> bool {
    event.ball == ball || event.kind == EventKind::Ball(ball)
}

/// Where a ball was when the event happened to it; in a pocket, where it is now.
fn place_at(sim: &Simulation, ball: usize, event: &Event) -> V2 {
    match event.kind {
        EventKind::Pocket(_) => sim.balls[ball].p,
        _ => back_to(&sim.balls[ball], sim.time, event.time),
    }
}

pub fn predict(position: &Simulation, shot: &Shot, reach_after: f64, reach_object: f64) -> Prediction {
    let struck = shot.struck;
    let mut prediction = Prediction::default();
    let mut sim = position.clone();
    sim.turn_balls = false;
    prediction.path.push(sim.balls[struck].p);
    sim.shoot(shot);

    // Up to the first ball met.
    let mut events = Vec::new();
    while prediction.hit.is_none() && prediction.struck_pocket.is_none() && sim.moving() && sim.time < 20.0 {
        events.clear();
        sim.advance(STEP, Some(&mut events));
        for event in events.iter().filter(|event| concerns(event, struck)) {
            match event.kind {
                EventKind::Ball(other) => {
                    let hit = if event.ball == struck { other } else { event.ball };
                    prediction.hit = Some(hit);
                    prediction.contact = back_to(&sim.balls[struck], sim.time, event.time);
                    prediction.path.push(prediction.contact);
                    prediction.object.push(back_to(&sim.balls[hit], sim.time, event.time));
                    prediction.after.push(prediction.contact);
                    break;
                }
                EventKind::Cushion => prediction.path.push(back_to(&sim.balls[struck], sim.time, event.time)),
                EventKind::Pocket(pocket) => {
                    prediction.struck_pocket = Some(pocket);
                    prediction.path.push(sim.balls[struck].p);
                    break;
                }
            }
        }
        if prediction.hit.is_none() && prediction.struck_pocket.is_none() {
            prediction.path.push(sim.balls[struck].p);
        }
    }

    if let Some(hit) = prediction.hit {
        // Both balls on from the contact: the struck one until its next contact, the other until a cushion, a ball
        // or a pocket.
        let (mut after_done, mut object_done) = (false, false);
        let end = sim.time + 6.0;
        while !(after_done && object_done) && sim.moving() && sim.time < end {
            events.clear();
            sim.advance(STEP, Some(&mut events));
            for event in &events {
                if concerns(event, struck) && !after_done {
                    prediction.after.push(place_at(&sim, struck, event));
                    after_done = true;
                }
                if concerns(event, hit) && !object_done {
                    prediction.object.push(place_at(&sim, hit, event));
                    if let EventKind::Pocket(pocket) = event.kind {
                        prediction.object_pocket = Some(pocket);
                    }
                    object_done = true;
                }
            }
            if !after_done {
                prediction.after.push(sim.balls[struck].p);
                after_done = path_length(&prediction.after) > reach_after || !sim.balls[struck].on_table;
            }
            if !object_done {
                prediction.object.push(sim.balls[hit].p);
            }
        }
    }

    prediction.path = simplify(&prediction.path, 0.0015);
    prediction.after = simplify(&prediction.after, 0.0015);
    clip(&mut prediction.after, reach_after);
    prediction.object = simplify(&prediction.object, 0.0015);
    clip(&mut prediction.object, reach_object);
    prediction
}

/// The pocket a ball rolling from `from` along `direction` heads for: the one whose mouth lies nearest the line.
pub fn pocket_along(table: &TableSpec, from: V2, direction: V2) -> Option<usize> {
    let d = direction.normalized();
    // How far off the line each pocket ahead lies, for its distance.
    let off = |pocket: usize| {
        let to = table.pockets[pocket].mouth - from;
        let along = to.dot(d);
        (along > 0.0).then(|| (d.cross(to).abs() / along, pocket))
    };
    (0..table.pockets.len()).filter_map(off).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, pocket)| pocket)
}
