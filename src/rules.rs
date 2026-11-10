//! The games: eight-ball and nine-ball on a pool table, and «Американка» (free pyramid) on a Russian one, with
//! their racks, fouls, ball in hand and the end of the game; and practice, one player shooting without fouls.

use std::f64::consts::TAU;
use std::fmt::Write as _;
use std::str::{FromStr, SplitAsciiWhitespace};

use crate::physics::{Ball, Event, EventKind, MAX_BALLS, Pocket, Quat, Simulation, TableKind, TableSpec, V2, v2};
use crate::random::Random;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameType {
    EightBall,
    NineBall,
    Americanka,
}

impl GameType {
    pub const ALL: [GameType; 3] = [GameType::EightBall, GameType::NineBall, GameType::Americanka];

    /// The table the game is played on.
    pub fn table(self) -> TableKind {
        if self == GameType::Americanka { TableKind::Pyramid } else { TableKind::Pool }
    }
}

/// In eight-ball: no group yet, the solids (1–7) or the stripes (9–15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    Open,
    Solids,
    Stripes,
}

impl Group {
    const ALL: [Group; 3] = [Group::Open, Group::Solids, Group::Stripes];

    pub fn holds(self, ball: usize) -> bool {
        match self {
            Group::Open => false,
            Group::Solids => (1..=7).contains(&ball),
            Group::Stripes => (9..=15).contains(&ball),
        }
    }

    fn other(self) -> Group {
        match self {
            Group::Open => Group::Open,
            Group::Solids => Group::Stripes,
            Group::Stripes => Group::Solids,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InHand {
    None,
    Kitchen,
    Anywhere,
}

impl InHand {
    const ALL: [InHand; 3] = [InHand::None, InHand::Kitchen, InHand::Anywhere];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foul {
    Scratch,
    Miss,
    WrongBall,
    NoRail,
    EightEarly,
    EightWrongPocket,
    EightFouled, // the eight went in on a stroke that was a foul
}

/// What a stroke did, from the events of its simulation.
#[derive(Clone, Debug, Default)]
pub struct ShotRecord {
    pub struck: usize,
    pub first_contact: Option<usize>,  // the first ball the struck ball touched
    pub rail_after_contact: bool,      // a ball met a cushion after that
    pub called_pocket: Option<usize>,  // where the eight is to go, in eight-ball
    pub pocketed: Vec<(usize, usize)>, // ball and pocket, in order
}

impl ShotRecord {
    pub fn new(struck: usize, events: &[Event], called_pocket: Option<usize>) -> ShotRecord {
        let mut record = ShotRecord { struck, called_pocket, ..ShotRecord::default() };
        for event in events {
            match event.kind {
                EventKind::Ball(other) => {
                    if record.first_contact.is_none() && (event.ball == struck || other == struck) {
                        record.first_contact = Some(if event.ball == struck { other } else { event.ball });
                    }
                }
                EventKind::Cushion => record.rail_after_contact |= record.first_contact.is_some(),
                EventKind::Pocket(pocket) => record.pocketed.push((event.ball, pocket)),
            }
        }
        record
    }

    /// The pocket a ball went into on this stroke.
    pub fn pocket_of(&self, ball: usize) -> Option<usize> {
        self.pocketed.iter().find(|(pocketed, _)| *pocketed == ball).map(|(_, pocket)| *pocket)
    }

    pub fn potted(&self, ball: usize) -> bool {
        self.pocket_of(ball).is_some()
    }
}

/// What the rules made of a stroke.
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    pub foul: Option<Foul>,
    pub keeps_turn: bool,
    pub winner: Option<usize>,    // the game is over
    pub respot: Vec<usize>,       // balls taken out of the pockets and set on the foot spot
    pub assigned: Group,          // eight-ball: the group the shooter now has
    pub scored: usize,            // Американка: the balls the shooter scored
    pub forfeited: Option<usize>, // Американка: a ball given back for a foul
}

#[derive(Clone, Debug)]
pub struct Match {
    pub game: GameType,
    pub practice: bool, // one player, no fouls
    pub to_play: usize,
    pub groups: [Group; 2],
    pub taken: [Vec<usize>; 2], // Американка: each player's balls
    pub break_shot: bool,
    pub in_hand: InHand,
    pub winner: Option<usize>,
}

impl Match {
    /// Американка: balls to win.
    pub const TARGET: usize = 8;

    pub fn new(game: GameType, practice: bool) -> Match {
        Match { game, practice, to_play: 0, groups: [Group::Open; 2], taken: Default::default(), break_shot: true, in_hand: InHand::Kitchen, winner: None }
    }

    pub fn score(&self, player: usize) -> usize {
        self.taken[player].len()
    }

    pub fn over(&self) -> bool {
        self.winner.is_some()
    }

    /// The balls the cue may strike: the cue ball, or in Американка (after the break) any ball.
    pub fn may_strike(&self, sim: &Simulation, ball: usize) -> bool {
        ball < sim.count && sim.balls[ball].on_table && (ball == 0 || (self.game == GameType::Americanka && !self.break_shot))
    }

    pub fn balls_left(&self, sim: &Simulation, group: Group) -> usize {
        (1..sim.count).filter(|ball| group.holds(*ball) && sim.balls[*ball].on_table).count()
    }

    /// Eight-ball: the player has cleared their group and plays the eight.
    pub fn on_eight(&self, sim: &Simulation, player: usize) -> bool {
        let group = self.groups[player];
        self.game == GameType::EightBall && group != Group::Open && self.balls_left(sim, group) == 0
    }

    /// The lowest ball on the table, in nine-ball.
    pub fn lowest(&self, sim: &Simulation) -> Option<usize> {
        (1..sim.count).find(|ball| sim.balls[*ball].on_table)
    }

    /// The balls that may be hit first, by a player.
    pub fn targets(&self, sim: &Simulation, player: usize) -> Vec<usize> {
        let on_table = |ball: &usize| sim.balls[*ball].on_table;
        match self.game {
            GameType::NineBall => self.lowest(sim).into_iter().collect(),
            GameType::EightBall if self.on_eight(sim, player) => Some(8).filter(on_table).into_iter().collect(),
            GameType::EightBall => {
                let allowed = |ball: &usize| match self.groups[player] {
                    Group::Open => *ball != 8 || self.break_shot,
                    group => group.holds(*ball),
                };
                (1..sim.count).filter(on_table).filter(allowed).collect()
            }
            GameType::Americanka => (0..sim.count).filter(on_table).collect(),
        }
    }
}

fn random_orientation(random: &mut Random) -> Quat {
    let (w, x, y, z) = (random.normal(), random.normal(), random.normal(), random.normal());
    let norm = (w * w + x * x + y * y + z * z).sqrt().max(1e-9);
    Quat { w: w / norm, x: x / norm, y: y / norm, z: z / norm }
}

fn set_ball(sim: &mut Simulation, ball: usize, p: V2, random: &mut Random) {
    sim.balls[ball] = Ball { p, q: random_orientation(random), ..Ball::default() };
}

/// The cue ball back on the table for a ball in hand: on the head spot or near it, to be moved by the player.
fn place_cue_ball(sim: &mut Simulation) {
    let table = sim.table();
    let radius = table.ball_radius;
    let middle = v2(table.head_string() - 2.0 * radius, 0.0);
    for ring in 0..40 {
        let places = (ring * 6).max(1);
        for k in 0..places {
            let (sin, cos) = (TAU * f64::from(k) / f64::from(places)).sin_cos();
            let p = middle + v2(cos, sin) * (f64::from(ring) * 2.2 * radius);
            if p.x < table.head_string() - radius && sim.free_spot(p, Some(0)) {
                sim.balls[0] = Ball { p, ..Ball::default() };
                return;
            }
        }
    }
}

/// Racks the balls for a new game; the cue ball waits in the kitchen.
pub fn rack(game: GameType, sim: &mut Simulation, random: &mut Random) {
    let table = sim.table();
    let (radius, gap) = (table.ball_radius, 1.0004);
    let foot = table.foot_spot();
    let spot = |row: usize, across: f64| foot + v2(row as f64 * 3f64.sqrt() * radius * gap, across * 2.0 * radius * gap);
    sim.count = if game == GameType::NineBall { 10 } else { 16 };
    sim.time = 0.0;
    sim.balls = [Ball::default(); MAX_BALLS];
    set_ball(sim, 0, v2(table.head_string() - 2.0 * radius, 0.0), random);

    // The balls row by row from the front, and how many stand in each row.
    let (rows, order): (&[usize], Vec<usize>) = match game {
        GameType::NineBall => {
            // A diamond: the one at the front, the nine in the middle.
            let mut rest = [2, 3, 4, 5, 6, 7, 8];
            random.shuffle(&mut rest);
            let mut order = vec![1];
            order.extend(&rest[..4]);
            order.insert(4, 9);
            order.extend(&rest[4..]);
            (&[1, 2, 3, 2, 1], order)
        }
        GameType::EightBall => {
            // A triangle of fifteen, the eight in the middle and a solid and a stripe in the back corners.
            let (mut solids, mut stripes) = ([1, 2, 3, 4, 5, 6, 7], [9, 10, 11, 12, 13, 14, 15]);
            random.shuffle(&mut solids);
            random.shuffle(&mut stripes);
            let mut order: Vec<usize> = solids[1..].iter().chain(&stripes[1..]).copied().collect();
            random.shuffle(&mut order);
            let (left, right) = if random.below(2) == 0 { (solids[0], stripes[0]) } else { (stripes[0], solids[0]) };
            order.insert(4, 8);
            order.insert(10, left);
            order.push(right);
            (&[1, 2, 3, 4, 5], order)
        }
        GameType::Americanka => {
            let mut order: Vec<usize> = (1..=15).collect();
            random.shuffle(&mut order);
            (&[1, 2, 3, 4, 5], order)
        }
    };
    let mut balls = order.into_iter();
    for (row, &length) in rows.iter().enumerate() {
        for (k, ball) in balls.by_ref().take(length).enumerate() {
            set_ball(sim, ball, spot(row, k as f64 - (length - 1) as f64 / 2.0), random);
        }
    }

    // No rack is perfect: the balls are a fraction of a millimetre off their places. Without that the break would
    // pass straight through rows lined up exactly, and leave most of the rack where it stood.
    let off = 0.0003 * radius / 0.028575;
    for ball in &mut sim.balls[1..sim.count] {
        ball.p = ball.p + v2(random.normal(), random.normal()) * off;
    }
}

/// Takes a ball out of its pocket and sets it on the foot spot, or the nearest free point behind it on the long line.
pub fn respot(sim: &mut Simulation, ball: usize) {
    let table = sim.table();
    let radius = table.ball_radius;
    let foot = table.foot_spot().x;
    let steps = |from: f64, step: f64| std::iter::successors(Some(from), move |at| Some(at + step));
    let behind = steps(foot, 0.25 * radius).take_while(|x| *x < table.length / 2.0 - radius).map(|x| v2(x, 0.0));
    let before = steps(foot, -0.25 * radius).take_while(|x| *x > -table.length / 2.0 + radius).map(|x| v2(x, 0.0));
    let beside = steps(0.0, 0.5 * radius).take_while(|z| *z < table.width / 2.0).flat_map(|z| [v2(foot, z), v2(foot, -z)]);
    if let Some(p) = behind.chain(before).chain(beside).find(|p| sim.free_spot(*p, Some(ball))) {
        sim.balls[ball] = Ball { p, q: sim.balls[ball].q, ..Ball::default() };
    }
}

/// Applies the rules to the stroke just played, `sim` holding the balls where they came to rest.
pub fn judge(game: &mut Match, sim: &mut Simulation, shot: &ShotRecord) -> Verdict {
    let mut verdict = Verdict::default();
    let (player, other) = (game.to_play, 1 - game.to_play);
    let break_shot = std::mem::replace(&mut game.break_shot, false);
    let americanka = game.game == GameType::Americanka;
    let object_pocketed = shot.pocketed.iter().any(|(ball, _)| *ball != shot.struck || americanka);
    let on_table = |sim: &Simulation, from: usize| sim.balls[from..sim.count].iter().filter(|ball| ball.on_table).count();

    if game.practice {
        // No fouls: the cue ball comes back in hand, and the table is cleared at leisure.
        if !americanka && shot.potted(0) {
            game.in_hand = InHand::Anywhere;
            place_cue_ball(sim);
        } else {
            game.in_hand = InHand::None;
        }
        verdict.keeps_turn = true;
        let cleared = if americanka { on_table(sim, 0) <= 1 } else { on_table(sim, 1) == 0 };
        if cleared {
            game.winner = Some(0);
            verdict.winner = Some(0);
        }
        return verdict;
    }

    if americanka {
        // Any ball may be struck; every ball pocketed by a fair stroke counts, the struck one too.
        if shot.first_contact.is_none() {
            verdict.foul = Some(Foul::Miss);
        } else if shot.pocketed.is_empty() && !shot.rail_after_contact {
            verdict.foul = Some(Foul::NoRail);
        }
        if verdict.foul.is_none() {
            game.taken[player].extend(shot.pocketed.iter().map(|(ball, _)| *ball));
            verdict.scored = shot.pocketed.len();
            verdict.keeps_turn = verdict.scored > 0;
            if game.score(player) >= Match::TARGET {
                game.winner = Some(player);
            }
        } else {
            // The balls just pocketed go back, and the offender gives up one of his.
            verdict.respot.extend(shot.pocketed.iter().map(|(ball, _)| *ball));
            verdict.forfeited = game.taken[player].pop();
            verdict.respot.extend(verdict.forfeited);
        }
        for ball in &verdict.respot {
            respot(sim, *ball);
        }
        game.in_hand = InHand::None;
        // With one ball left there is nothing to strike it at: the higher score wins.
        if game.winner.is_none() && on_table(sim, 0) < 2 {
            game.winner = Some(usize::from(game.score(0) < game.score(1)));
        }
        verdict.winner = game.winner;
        if !verdict.keeps_turn {
            game.to_play = other;
        }
        return verdict;
    }

    let scratch = shot.potted(0);
    if game.game == GameType::NineBall {
        // The lowest ball on the table before the stroke must be hit first.
        let lowest = (1..sim.count).find(|ball| sim.balls[*ball].on_table || shot.potted(*ball));
        verdict.foul = if scratch {
            Some(Foul::Scratch)
        } else if shot.first_contact.is_none() {
            Some(Foul::Miss)
        } else if shot.first_contact != lowest {
            Some(Foul::WrongBall)
        } else if !break_shot && !object_pocketed && !shot.rail_after_contact {
            Some(Foul::NoRail)
        } else {
            None
        };
        if shot.potted(9) {
            if verdict.foul.is_none() {
                game.winner = Some(player);
            } else {
                verdict.respot.push(9);
            }
        }
        verdict.keeps_turn = verdict.foul.is_none() && object_pocketed;
    } else {
        let group = game.groups[player];
        let group_before = (1..sim.count).filter(|ball| group.holds(*ball) && (sim.balls[*ball].on_table || shot.potted(*ball))).count();
        let on_eight = group != Group::Open && group_before == 0;
        let wrong_ball = |first: usize| match group {
            _ if on_eight => first != 8,
            Group::Open => first == 8,
            group => !group.holds(first),
        };
        verdict.foul = match shot.first_contact {
            _ if scratch => Some(Foul::Scratch),
            None => Some(Foul::Miss),
            Some(first) if !break_shot && wrong_ball(first) => Some(Foul::WrongBall),
            Some(_) if !break_shot && !object_pocketed && !shot.rail_after_contact => Some(Foul::NoRail),
            Some(_) => None,
        };

        if shot.potted(8) {
            if break_shot {
                verdict.respot.push(8);
            } else {
                // The eight ends the game: for the shooter only when it was due, fairly struck, and went where it was called.
                let wrong_pocket = shot.called_pocket.is_some() && shot.pocket_of(8) != shot.called_pocket;
                verdict.foul = if !on_eight {
                    Some(Foul::EightEarly)
                } else if verdict.foul.is_some() {
                    Some(Foul::EightFouled)
                } else if wrong_pocket {
                    Some(Foul::EightWrongPocket)
                } else {
                    None
                };
                game.winner = Some(if verdict.foul.is_none() { player } else { other });
            }
        }
        if game.winner.is_none() && verdict.foul.is_none() {
            let mut mine = group;
            if group == Group::Open && !break_shot {
                // The first ball pocketed after the break decides the groups.
                if let Some((ball, _)) = shot.pocketed.iter().find(|(ball, _)| *ball != 0 && *ball != 8) {
                    mine = if *ball < 8 { Group::Solids } else { Group::Stripes };
                    game.groups[player] = mine;
                    game.groups[other] = mine.other();
                    verdict.assigned = mine;
                }
            }
            verdict.keeps_turn = shot.pocketed.iter().any(|(ball, _)| if break_shot { *ball != 0 } else { mine.holds(*ball) });
        }
    }
    verdict.winner = game.winner;

    for ball in &verdict.respot {
        respot(sim, *ball);
    }
    if verdict.foul.is_some() && game.winner.is_none() {
        game.in_hand = if break_shot && scratch { InHand::Kitchen } else { InHand::Anywhere };
        if scratch {
            place_cue_ball(sim);
        }
    } else {
        game.in_hand = InHand::None;
    }
    if !verdict.keeps_turn {
        game.to_play = other;
    }
    verdict
}

// The match and the balls as text, for the settings file ----------------------------------------------

/// A number that stands for no player, pocket or ball.
fn number(index: Option<usize>) -> i32 {
    index.map_or(-1, |index| index as i32)
}

pub fn serialize(game: &Match, sim: &Simulation) -> String {
    let [first, second] = game.groups;
    let mut text = format!(
        "B1 {} {} {} {} {} {} {} {}",
        game.game as i32,
        i32::from(game.practice),
        game.to_play,
        first as i32,
        second as i32,
        i32::from(game.break_shot),
        game.in_hand as i32,
        number(game.winner)
    );
    let mut add = |value: &dyn std::fmt::Display| write!(text, " {value}").expect("writing to a string does not fail");
    for taken in &game.taken {
        add(&taken.len());
        taken.iter().for_each(|ball| add(ball));
    }
    add(&sim.count);
    for ball in sim.in_play() {
        add(&i32::from(!ball.on_table));
        add(&number(ball.pocket));
        for value in [ball.p.x, ball.p.z, ball.q.w, ball.q.x, ball.q.y, ball.q.z] {
            add(&value);
        }
    }
    text
}

/// The next of the text's words, as a number.
fn read<T: FromStr>(words: &mut SplitAsciiWhitespace) -> Option<T> {
    words.next()?.parse().ok()
}

/// The next number, which says which of a few choices is meant.
fn choice<T: Copy>(words: &mut SplitAsciiWhitespace, choices: &[T]) -> Option<T> {
    choices.get(read::<usize>(words)?).copied()
}

/// A player, a pocket or a ball below `limit`, or none where the text has -1.
fn index(words: &mut SplitAsciiWhitespace, limit: usize) -> Option<Option<usize>> {
    match read::<i32>(words)? {
        -1 => Some(None),
        value => usize::try_from(value).ok().filter(|value| *value < limit).map(Some),
    }
}

/// Whether a ball may lie at a place: between the cushions, which meet it above its middle and so let it a little
/// nearer than its radius, or in the jaws of a pocket short of the hole.
fn may_rest(table: &TableSpec, p: V2) -> bool {
    let reach = table.contact_radius - 1e-6;
    let between_cushions = p.x.abs() <= table.length / 2.0 - reach && p.z.abs() <= table.width / 2.0 - reach;
    let in_jaws = |pocket: &Pocket| (p - pocket.mouth).length() < (pocket.hole - pocket.mouth).length() + pocket.hole_radius;
    p.x.is_finite() && p.z.is_finite() && (between_cushions || table.pockets.iter().any(in_jaws))
}

/// A game read back from its text, on the table it is played on; nothing if the text is not a game that can go on.
pub fn deserialize(text: &str) -> Option<(Match, Simulation)> {
    let words = &mut text.split_ascii_whitespace();
    if words.next()? != "B1" {
        return None;
    }
    let mut game = Match::new(choice(words, &GameType::ALL)?, read::<i32>(words)? != 0);
    game.to_play = read::<usize>(words).filter(|player| *player < 2)?;
    game.groups = [choice(words, &Group::ALL)?, choice(words, &Group::ALL)?];
    game.break_shot = read::<i32>(words)? != 0;
    game.in_hand = choice(words, &InHand::ALL)?;
    game.winner = index(words, 2)?;
    for taken in &mut game.taken {
        let count = read::<usize>(words).filter(|count| *count <= MAX_BALLS)?;
        *taken = (0..count).map(|_| read::<usize>(words).filter(|ball| *ball < MAX_BALLS)).collect::<Option<_>>()?;
    }

    let table = TableSpec::of(game.game.table());
    let mut sim = Simulation::new(table);
    sim.count = read::<usize>(words).filter(|count| (2..=MAX_BALLS).contains(count))?;
    for ball in 0..sim.count {
        let on_table = match read::<i32>(words)? {
            0 => true,
            1 => false,
            _ => return None,
        };
        let pocket = index(words, 6)?;
        let mut numbers = [0.0f64; 6];
        for value in &mut numbers {
            *value = read(words)?;
        }
        let [x, z, qw, qx, qy, qz] = numbers;
        let p = v2(x, z);
        if on_table && !may_rest(table, p) {
            return None;
        }
        sim.balls[ball] = Ball { p, q: Quat { w: qw, x: qx, y: qy, z: qz }, on_table, pocket, ..Ball::default() };
    }
    Some((game, sim))
}
