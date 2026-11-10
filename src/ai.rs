//! The computer player. For each ball it may strike, each ball it may pot and each pocket it finds the line
//! through the ghost ball, keeps the clear and easy ones, plays them out with a few speeds and spins to see
//! where the balls stop and how easy the next shot is, tests the best against its own unsteadiness, and plays
//! safe when nothing is likely to go in. Lower levels look at fewer shots and strike less accurately.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use crate::physics::{Ball, Event, Simulation, TableKind, TableSpec, V2, v2};
use crate::random::Random;
use crate::rules::{GameType, InHand, Match, ShotRecord, judge};
use crate::shot::{Shot, max_speed, play};

struct LevelSpec {
    candidates: usize, // pots looked at closely
    // Variants of each.
    speeds: usize,
    spins: usize,
    aim: f64,   // the spread of the aim, degrees
    speed: f64, // of the speed, as a fraction
    spin: f64,  // of the point struck, as a fraction of the radius
    finalists: usize,
    samples: usize,
}

const LEVELS: [LevelSpec; 5] = [
    LevelSpec { candidates: 4, speeds: 1, spins: 1, aim: 1.5, speed: 0.12, spin: 0.14, finalists: 1, samples: 3 },
    LevelSpec { candidates: 8, speeds: 1, spins: 1, aim: 0.85, speed: 0.08, spin: 0.1, finalists: 2, samples: 4 },
    LevelSpec { candidates: 14, speeds: 2, spins: 3, aim: 0.42, speed: 0.05, spin: 0.06, finalists: 3, samples: 5 },
    LevelSpec { candidates: 26, speeds: 3, spins: 3, aim: 0.18, speed: 0.03, spin: 0.035, finalists: 5, samples: 8 },
    LevelSpec { candidates: 40, speeds: 3, spins: 3, aim: 0.07, speed: 0.015, spin: 0.015, finalists: 6, samples: 12 },
];

/// A stroke thought of, with how easy it looks and what playing it out showed it to be worth.
#[derive(Clone, Copy)]
struct Candidate {
    shot: Shot,
    quality: f64,
    worth: f64,
}

fn rotate(v: V2, angle: f64) -> V2 {
    let (s, c) = angle.sin_cos();
    v2(v.x * c - v.z * s, v.x * s + v.z * c)
}

fn distance_to_segment(p: V2, a: V2, b: V2) -> f64 {
    let ab = b - a;
    let length = ab.dot(ab);
    let t = if length > 1e-12 { ((p - a).dot(ab) / length).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// No ball but the two named comes within `clearance` of the line from a to b.
fn clear(sim: &Simulation, a: V2, b: V2, skip: [usize; 2], clearance: f64) -> bool {
    let off_the_line = |(index, ball): (usize, &Ball)| skip.contains(&index) || !ball.on_table || distance_to_segment(ball.p, a, b) >= clearance;
    sim.in_play().iter().enumerate().all(off_the_line)
}

/// Enough speed for the struck ball to send the other `to_pocket` metres, still rolling at the pocket, after a
/// cut whose cosine is `cut`.
fn pot_speed(table: &TableSpec, to_ghost: f64, to_pocket: f64, cut: f64) -> f64 {
    const G: f64 = 9.81;
    let object_speed = (2.0 * table.roll_friction * G * (to_pocket + 0.35)).sqrt() * 1.3 + 0.15;
    let at_contact = object_speed / (cut * (1.0 + table.ball_restitution) / 2.0).max(0.2);
    let start = (at_contact * at_contact + 2.0 * table.roll_friction * G * to_ghost * 1.5).sqrt();
    start.clamp(0.5, max_speed(table.kind) * 0.85)
}

fn strikable(sim: &Simulation, game: &Match) -> Vec<usize> {
    (0..sim.count).filter(|ball| game.may_strike(sim, *ball)).collect()
}

/// What a stroke is worth to `me`, from where the balls stopped: winning or losing, fouls, balls scored, and the
/// next shot, mine or the other side's.
fn worth(game: &Match, after: &Simulation, shot: &Shot, events: &[Event], me: usize) -> f64 {
    let (mut next, mut sim) = (game.clone(), after.clone());
    let verdict = judge(&mut next, &mut sim, &ShotRecord::new(shot.struck, events, shot.called_pocket));
    if let Some(winner) = next.winner {
        return if winner == me { 1000.0 } else { -1000.0 };
    }
    let americanka = game.game == GameType::Americanka;
    let mut worth = 0.0;
    if verdict.foul.is_some() {
        worth -= if americanka { 110.0 } else { 170.0 };
    }
    if americanka {
        let lead = next.score(me) as f64 - next.score(1 - me) as f64;
        worth += 110.0 * verdict.scored as f64 - if verdict.forfeited.is_some() { 60.0 } else { 0.0 } + 25.0 * lead;
    }
    if verdict.keeps_turn {
        worth += 100.0 + 80.0 * best_chance(&sim, &next, me);
    } else {
        worth -= 75.0 * best_chance(&sim, &next, 1 - me);
    }
    worth
}

/// The stroke as an unsteady hand would play it.
fn with_noise(mut shot: Shot, level: &LevelSpec, random: &mut Random, kind: TableKind) -> Shot {
    shot.direction = rotate(shot.direction, random.normal() * level.aim.to_radians());
    shot.speed = (shot.speed * (1.0 + random.normal() * level.speed)).clamp(0.2, max_speed(kind));
    shot.side += random.normal() * level.spin;
    shot.vertical += random.normal() * level.spin;
    let offset = shot.side.hypot(shot.vertical);
    if offset > 0.5 {
        shot.side *= 0.5 / offset;
        shot.vertical *= 0.5 / offset;
    }
    shot
}

/// The line to the ghost ball for potting `target` into `pocket` with `struck`, if clear: the direction and how
/// easy it is, 0 to 1.
pub fn line(sim: &Simulation, struck: usize, target: usize, pocket: usize) -> Option<(V2, f64)> {
    let table = sim.table();
    let radius = table.ball_radius;
    let (from, object, pocket) = (sim.balls[struck].p, sim.balls[target].p, &table.pockets[pocket]);
    let aim = pocket.mouth + pocket.axis * (0.25 * radius);
    let to_pocket = (aim - object).length();
    if to_pocket < 1e-6 {
        return None;
    }
    let u = (aim - object) * (1.0 / to_pocket);
    // A pocket takes a ball from in front; a middle pocket refuses steep ones.
    let approach = u.dot(pocket.axis);
    if approach < if pocket.corner { 0.4 } else { 0.62 } {
        return None;
    }
    let ghost = object - u * (2.0 * radius);
    let to_ghost = (ghost - from).length();
    if to_ghost < 1e-6 {
        return None;
    }
    let line = (ghost - from) * (1.0 / to_ghost);
    let cut = line.dot(u);
    let on_table = ghost.x.abs() <= table.length / 2.0 - radius * 0.9 && ghost.z.abs() <= table.width / 2.0 - radius * 0.9;
    let reach = 2.0 * radius - 1e-4;
    if cut < 0.17 || !on_table || !clear(sim, from, ghost, [struck, target], reach) || !clear(sim, object, aim, [target, struck], reach) {
        return None;
    }
    let ease = cut.powf(1.6) * approach.powf(0.6) / (1.0 + 0.8 * to_ghost + 1.0 * to_pocket);
    Some((line, (ease * 1.6).min(1.0)))
}

/// The easiest pot the player could try from this position, 0 to 1.
pub fn best_chance(sim: &Simulation, game: &Match, player: usize) -> f64 {
    if game.over() {
        return 0.0;
    }
    if game.in_hand != InHand::None {
        return 0.9;
    }
    let targets = game.targets(sim, player);
    let mut best: f64 = 0.0;
    for struck in strikable(sim, game) {
        for target in targets.iter().copied().filter(|target| *target != struck) {
            for pocket in 0..sim.table().pockets.len() {
                if let Some((_, ease)) = line(sim, struck, target, pocket) {
                    best = best.max(ease);
                }
            }
        }
    }
    best
}

/// The break: from the kitchen into the head of the rack, hard.
fn break_shot(position: &Simulation, random: &mut Random) -> Shot {
    let table = position.table();
    let radius = table.ball_radius;
    let pool = table.kind == TableKind::Pool;
    let spot = v2(table.head_string() - 0.04, if pool { 0.22 } else { 0.08 } * random.between(-1.0, 1.0) * table.width / 2.0);
    let mut apex = table.foot_spot();
    for ball in position.in_play().iter().skip(1) {
        if ball.on_table && ball.p.x < apex.x + radius {
            apex = ball.p;
        }
    }
    let direction = (apex + v2(0.0, random.between(-1.0, 1.0) * radius * 0.15) - spot).normalized();
    Shot { struck: 0, direction, speed: if pool { 8.0 } else { 5.5 }, vertical: -0.12, place: Some(spot), ..Shot::default() }
}

/// Where to put a ball in hand: behind each target, in line with each pocket, a little off it; the best few.
fn spots_in_hand(position: &Simulation, game: &Match, me: usize) -> Vec<V2> {
    let table = position.table();
    let radius = table.ball_radius;
    let mut ranked = Vec::new();
    let mut probe = position.clone();
    for target in game.targets(position, me).into_iter().filter(|target| *target != 0) {
        let object = position.balls[target].p;
        for (pocket, shape) in table.pockets.iter().enumerate() {
            let u = (shape.mouth - object).normalized();
            for distance in [0.15, 0.32, 0.55] {
                for angle in [0.0, 0.3, -0.3] {
                    let spot = object - rotate(u, angle) * (2.0 * radius + distance);
                    let in_kitchen = spot.x <= table.head_string() - radius;
                    if (game.in_hand == InHand::Kitchen && !in_kitchen) || !position.free_spot(spot, Some(0)) {
                        continue;
                    }
                    probe.balls[0].p = spot;
                    if let Some((_, ease)) = line(&probe, 0, target, pocket) {
                        ranked.push((ease, spot));
                    }
                }
            }
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut spots: Vec<V2> = ranked.into_iter().take(10).map(|(_, spot)| spot).collect();
    if spots.is_empty() {
        spots.push(position.balls[0].p);
    }
    spots
}

/// The stroke the computer plays; a stop asked for cuts the thinking short.
pub fn choose(position: &Simulation, game: &Match, level: i32, seed: u64, stop: &AtomicBool) -> Shot {
    let spec = &LEVELS[(level.clamp(1, 5) - 1) as usize];
    let mut random = Random::new(seed);
    let table = position.table();
    let radius = table.ball_radius;
    let me = game.to_play;
    let stopped = || stop.load(Ordering::Relaxed);
    if game.break_shot {
        return with_noise(break_shot(position, &mut random), spec, &mut random, table.kind);
    }

    // The pots, easiest first; with the ball in hand, from each of the places to put it.
    let in_hand = game.in_hand != InHand::None && position.balls[0].on_table;
    let spots: Vec<Option<V2>> = if in_hand { spots_in_hand(position, game, me).into_iter().map(Some).collect() } else { vec![None] };
    let mut options = Vec::new();
    for spot in spots {
        let mut base = position.clone();
        if let Some(spot) = spot {
            base.balls[0].p = spot;
        }
        let targets = game.targets(&base, me);
        for struck in strikable(&base, game) {
            for target in targets.iter().copied().filter(|target| *target != struck) {
                for (pocket, shape) in table.pockets.iter().enumerate() {
                    let Some((direction, quality)) = line(&base, struck, target, pocket) else { continue };
                    let object = base.balls[target].p;
                    let ghost = object - (shape.mouth - object).normalized() * (2.0 * radius);
                    let cut = direction.dot((shape.mouth - ghost).normalized());
                    let shot = Shot {
                        struck,
                        direction,
                        speed: pot_speed(table, (ghost - base.balls[struck].p).length(), (shape.mouth - object).length(), cut),
                        called_pocket: (game.game == GameType::EightBall && target == 8).then_some(pocket),
                        place: spot,
                        ..Shot::default()
                    };
                    options.push(Candidate { shot, quality, worth: -1e9 });
                }
            }
        }
    }
    options.sort_by(|a, b| b.quality.total_cmp(&a.quality));
    options.truncate(spec.candidates);

    // Each played out with a few speeds and spins, for the position after it.
    let mut tried = Vec::new();
    let mut events = Vec::new();
    let speed_factors = match spec.speeds {
        1 => [1.0, 1.0, 1.0],
        2 => [0.85, 1.25, 1.25],
        _ => [0.75, 1.0, 1.4],
    };
    let spins = [0.0, 0.35, -0.35];
    for option in &options {
        for factor in &speed_factors[..spec.speeds] {
            for spin in &spins[..spec.spins] {
                if stopped() {
                    return option.shot;
                }
                let mut variant = *option;
                variant.shot.speed = (option.shot.speed * factor).clamp(0.4, max_speed(table.kind));
                variant.shot.vertical = *spin;
                events.clear();
                let after = play(position, &variant.shot, Some(&mut events));
                variant.worth = worth(game, &after, &variant.shot, &events, me);
                tried.push(variant);
            }
        }
    }

    // Nothing promising: play safe, touching a ball the rules allow and leaving the other side little.
    let best_pot = tried.iter().map(|candidate| candidate.worth).fold(-1e9, f64::max);
    if best_pot < 60.0 {
        let struck_balls = if in_hand { vec![0] } else { strikable(position, game) };
        let targets = game.targets(position, me);
        let mut budget = 160;
        for struck in struck_balls {
            for target in targets.iter().copied().filter(|target| *target != struck) {
                let (from, to) = (position.balls[struck].p, position.balls[target].p);
                let across = (to - from).normalized().perpendicular();
                let mut attempt = |direction: V2, speed: f64| {
                    if budget == 0 || stopped() {
                        return;
                    }
                    budget -= 1;
                    let shot = Shot { struck, direction, speed, ..Shot::default() };
                    events.clear();
                    let after = play(position, &shot, Some(&mut events));
                    tried.push(Candidate { shot, quality: 0.0, worth: worth(game, &after, &shot, &events, me) });
                };
                for thickness in [-0.8, -0.35, 0.0, 0.35, 0.8] {
                    for speed in [0.9, 1.6, 2.6] {
                        attempt((to + across * (thickness * 2.0 * radius) - from).normalized(), speed);
                    }
                }
                // Hidden behind other balls: off a cushion, aiming at the target's image in it.
                if !clear(position, from, to, [struck, target], 2.0 * radius - 1e-4) {
                    let (x, z) = (table.length / 2.0 - table.contact_radius, table.width / 2.0 - table.contact_radius);
                    for image in [v2(2.0 * x - to.x, to.z), v2(-2.0 * x - to.x, to.z), v2(to.x, 2.0 * z - to.z), v2(to.x, -2.0 * z - to.z)] {
                        for speed in [1.6, 2.8] {
                            attempt((image - from).normalized(), speed);
                        }
                    }
                }
            }
        }
    }
    if tried.is_empty() {
        // Hemmed in: at least hit something.
        let struck = strikable(position, game).first().copied().unwrap_or(0);
        let target = game.targets(position, me).first().copied().unwrap_or(struck);
        let shot = Shot { struck, direction: (position.balls[target].p - position.balls[struck].p).normalized(), speed: 2.5, ..Shot::default() };
        return with_noise(shot, spec, &mut random, table.kind);
    }

    // The best few tested against the computer's own unsteadiness.
    tried.sort_by(|a, b| b.worth.total_cmp(&a.worth));
    let mut best = (tried[0].shot, -1e18);
    for finalist in tried.iter().take(spec.finalists) {
        let mut total = 0.0;
        for _ in 0..spec.samples {
            if stopped() {
                return best.0;
            }
            let noisy = with_noise(finalist.shot, spec, &mut random, table.kind);
            events.clear();
            let after = play(position, &noisy, Some(&mut events));
            total += worth(game, &after, &noisy, &events, me);
        }
        let score = 0.35 * finalist.worth + 0.65 * total / spec.samples as f64;
        if score > best.1 {
            best = (finalist.shot, score);
        }
    }
    with_noise(best.0, spec, &mut random, table.kind)
}

/// Runs a computation on a thread of its own; the window polls for the result.
pub struct Worker<T> {
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    result: Arc<Mutex<Option<T>>>,
}

impl<T> Default for Worker<T> {
    fn default() -> Worker<T> {
        Worker { thread: None, stop: Arc::default(), result: Arc::default() }
    }
}

impl<T> Worker<T> {
    pub fn cancel(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
        self.take();
    }

    pub fn take(&mut self) -> Option<T> {
        self.result.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T: Send + 'static> Worker<T> {
    /// Starts a computation, which is to stop early once the flag it is given is set.
    pub fn start(&mut self, function: impl FnOnce(&AtomicBool) -> T + Send + 'static) {
        self.cancel();
        self.stop = Arc::default();
        let (stop, result) = (self.stop.clone(), self.result.clone());
        self.thread = Some(std::thread::spawn(move || {
            let found = function(&stop);
            if !stop.load(Ordering::Relaxed) {
                *result.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
            }
        }));
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}
