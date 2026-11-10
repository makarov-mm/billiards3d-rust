//! The game's window: it runs the matches, the computer players and the interface, and draws them.

mod widgets;
mod window;

use std::f64::consts::TAU;
use std::time::Instant;

use winit::event_loop::ActiveEventLoop;
use winit::keyboard::ModifiersState;

use crate::Result;
use crate::ai::{self, Worker};
use crate::camera::{CameraMode, TableCamera};
use crate::gfx;
use crate::math::{Mat4, Vec3, Vec4, lerp, smooth_step, vec2, vec3, vec4};
use crate::physics::{Ball, Event, EventKind, MAX_BALLS, Quat, Simulation, TableKind, TableSpec, V2, V3, v2};
use crate::platform::GlWindow;
use crate::prediction::{self, Prediction};
use crate::random::Random;
use crate::renderer::{BallDraw, FrostedPanel, Renderer, Scene};
use crate::rules::{self, Foul, GameType, Group, InHand, Match, ShotRecord, Verdict};
use crate::settings::{Settings, WindowPlacement};
use crate::shot::{self, Shot};
use crate::sound::{Effect, SoundBank};
use crate::strings::{Language, Str, fill, tr};
use crate::table_view::{TableView, ball_matrix};
use crate::text::FontLibrary;
use crate::themes::{THEME_COUNT, themes};
use crate::ui::{self, FontId, Painter, Rect, rect, rgb, rgba};

pub use window::run;

use widgets::{MUTED_COLOR, TEXT_COLOR, Toast};
use window::{Key, Pointer};

// The window's size where none is remembered, and its smallest, on a screen of the usual scale.
const DEFAULT_SIZE: (f64, f64) = (1560.0, 920.0);
const MIN_SIZE: (f64, f64) = (960.0, 680.0);

const FULL_PULL: f32 = 230.0; // pixels the pointer travels to draw the cue back all the way
const MAX_SPIN: f32 = 0.6; // how far from the middle the cue may strike, as a share of the radius
const MIN_THINK: f32 = 0.6; // seconds the computer takes over a stroke, at least
const PLACE_TIME: f32 = 0.7; // seconds the computer takes to put a ball in hand down
const FOLLOW_TIME: f32 = 0.4; // the cue stays in sight after striking

// The widgets; a selector takes two numbers, one for each of its arrows.
const HELP_BUTTON: i32 = 1;
const NEW_GAME_BUTTON: i32 = 2;
const UNDO_BUTTON: i32 = 3;
const CAMERA_BUTTON: i32 = 4;
const POWER_BAR: i32 = 5;
const SPIN_BALL: i32 = 6;
const GAME_SELECTOR: i32 = 7;
const MODE_SELECTOR: i32 = 9;
const LEVEL_SELECTOR: i32 = 11;
const AIM_SELECTOR: i32 = 13;
const THEME_SELECTOR: i32 = 15;
const SOUND_BUTTON: i32 = 17;
const LANGUAGE_BUTTON: i32 = 18;
const HELP_CLOSE: i32 = 101;

const FOUL_COLOR: ui::Color = rgb(255, 146, 124);

/// The pool balls' colors, for the icons of the interface.
const POOL_COLORS: [ui::Color; 8] =
    [rgb(248, 184, 22), rgb(30, 72, 196), rgb(214, 38, 36), rgb(104, 48, 164), rgb(246, 114, 26), rgb(26, 134, 68), rgb(136, 36, 32), rgb(26, 26, 30)];

const HELP_ROWS: usize = 13; // in the longer of the two columns
const HELP_WIDTH: f32 = 900.0;
const HELP_ROW: f32 = 26.0;
const HELP_PAD: f32 = 28.0;

/// The keys of the help, each with what it does: a column of the mouse and the stroke, a column of the game and
/// the settings.
const HELP_LINES: [(Option<Str>, &str, Str); 2 * HELP_ROWS - 1] = [
    (Some(Str::KeyMove), "", Str::HelpAim),
    (Some(Str::KeyShiftMove), "", Str::HelpFineAim),
    (Some(Str::KeyPull), "", Str::HelpStrike),
    (Some(Str::KeyClick), "", Str::HelpClick),
    (Some(Str::KeyDragCue), "", Str::HelpPlace),
    (Some(Str::KeyRightDrag), "", Str::HelpRotate),
    (Some(Str::KeyWheel), "", Str::HelpZoom),
    (None, "Space", Str::HelpShoot),
    (None, "↑  ↓", Str::HelpPower),
    (None, "←  →", Str::HelpTurn),
    (None, "W  A  S  D", Str::HelpSpin),
    (None, "X", Str::HelpCenter),
    (None, "C", Str::HelpCamera),
    (None, "G", Str::HelpGuide),
    (None, "Ctrl+Z  Backspace", Str::HelpUndo),
    (None, "N", Str::HelpNew),
    (None, "B", Str::HelpGame),
    (None, "M", Str::HelpMode),
    (None, "1 – 5", Str::HelpLevel),
    (None, "T", Str::HelpTheme),
    (None, "V", Str::HelpSound),
    (None, "L", Str::HelpLanguage),
    (None, "Tab", Str::HelpPanel),
    (None, "F11  Alt+Enter", Str::HelpFullScreen),
    (None, "Esc  F1", Str::HelpClose),
];

/// Who plays whom.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    VsComputer,
    TwoPlayers,
    Practice,
    Demo,
}

impl Mode {
    const ALL: [Mode; 4] = [Mode::VsComputer, Mode::TwoPlayers, Mode::Practice, Mode::Demo];

    fn name(self) -> Str {
        match self {
            Mode::VsComputer => Str::ModeComputer,
            Mode::TwoPlayers => Str::ModeTwoPlayers,
            Mode::Practice => Str::ModePractice,
            Mode::Demo => Str::ModeDemo,
        }
    }
}

/// How much of the stroke's outcome is drawn on the cloth.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AimLines {
    Full,
    Short,
    Off,
}

impl AimLines {
    const ALL: [AimLines; 3] = [AimLines::Full, AimLines::Short, AimLines::Off];

    fn name(self) -> Str {
        match self {
            AimLines::Full => Str::AimFull,
            AimLines::Short => Str::AimShort,
            AimLines::Off => Str::AimOff,
        }
    }
}

/// Between strokes the game is ready for one; a computer thinks, then shows its aim; the cue strikes; the balls
/// roll; or the game is over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Ready,
    Thinking,
    Presenting,
    Stroke,
    Rolling,
    Over,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    None,
    Strike,
    PlaceBall,
    TurnCamera,
}

/// The game before a stroke: what taking the stroke back returns to.
struct Snapshot {
    game: Match,
    sim: Simulation,
    history: usize,
    shots: u32,
}

/// What a line of the history tells of, numbered as the settings keep it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryKind {
    Stroke,
    Foul,
    End, // of the game
}

impl HistoryKind {
    fn from_digit(digit: char) -> Option<HistoryKind> {
        match digit {
            '0' => Some(HistoryKind::Stroke),
            '1' => Some(HistoryKind::Foul),
            '2' => Some(HistoryKind::End),
            _ => None,
        }
    }
}

struct HistoryLine {
    text: String,
    kind: HistoryKind,
}

/// The cue's stroke: drawn back from where it is, held there, then driven forward to the ball.
#[derive(Clone, Copy, Default)]
struct Stroke {
    clock: f32,
    from: f32,
    to: f32,
    back: f32, // the seconds each part takes
    hold: f32,
    forward: f32,
}

/// The computer showing its stroke: the aim as it was when it made up its mind, turned from there to its own.
#[derive(Clone, Copy, Default)]
struct Presentation {
    clock: f32,
    spot: V2, // where the cue ball was
    aim: V2,
    power: f32,
    side: f32,
    vertical: f32,
}

/// The choice a number of steps on from one of a row, round and round.
fn stepped<T: Copy + PartialEq>(all: &[T], current: T, steps: i32) -> T {
    let index = all.iter().position(|choice| *choice == current).unwrap_or(0) as i32;
    all[(index + steps).rem_euclid(all.len() as i32) as usize]
}

fn game_name(game: GameType) -> Str {
    match game {
        GameType::EightBall => Str::GameEight,
        GameType::NineBall => Str::GameNine,
        GameType::Americanka => Str::GameAmericanka,
    }
}

fn camera_name(mode: CameraMode) -> Str {
    match mode {
        CameraMode::Overview => Str::CameraOverview,
        CameraMode::Behind => Str::CameraBehind,
        CameraMode::Top => Str::CameraTop,
    }
}

fn foul_name(foul: Foul) -> Str {
    match foul {
        Foul::Scratch => Str::FoulScratch,
        Foul::Miss => Str::FoulMiss,
        Foul::WrongBall => Str::FoulWrongBall,
        Foul::NoRail => Str::FoulNoRail,
        Foul::EightEarly => Str::FoulEightEarly,
        Foul::EightWrongPocket => Str::FoulEightWrongPocket,
        Foul::EightFouled => Str::FoulEightOnFoul,
    }
}

/// The news that a player has a group of balls, in eight-ball.
fn group_news(group: Group) -> Option<Str> {
    match group {
        Group::Open => None,
        Group::Solids => Some(Str::LogSolids),
        Group::Stripes => Some(Str::LogStripes),
    }
}

fn rotate(v: V2, angle: f64) -> V2 {
    let (sin, cos) = angle.sin_cos();
    v2(v.x * cos - v.z * sin, v.x * sin + v.z * cos)
}

fn angle_of(v: V2) -> f64 {
    v.z.atan2(v.x)
}

/// How far the cue is drawn back for a stroke of the given power.
fn pull_for(power: f32) -> f32 {
    0.02 + 0.2 * power
}

/// The cue, its tip `pull` behind the point it strikes and raised to clear the cushion and the rail behind the ball.
fn cue_matrix(table: &TableSpec, center: Vec3, aim: V2, side: f32, vertical: f32, pull: f32) -> Mat4 {
    let radius = table.ball_radius as f32;
    let aim = aim.normalized();
    let d = vec3(aim.x as f32, 0.0, aim.z as f32);
    let up = Vec3::Y;
    let right = vec3(-d.z, 0.0, d.x);
    let depth = (1.0 - side * side - vertical * vertical).max(0.0).sqrt() * radius;
    let contact = center - d * depth + right * (side * radius) + up * (vertical * radius);

    // How far behind the ball the cushion's nose is.
    let (half_length, half_width) = ((table.length / 2.0) as f32, (table.width / 2.0) as f32);
    let mut behind = 10.0f32;
    if d.x < -1e-5 {
        behind = behind.min((half_length - center.x) / -d.x);
    } else if d.x > 1e-5 {
        behind = behind.min((center.x + half_length) / d.x);
    }
    if d.z < -1e-5 {
        behind = behind.min((half_width - center.z) / -d.z);
    } else if d.z > 1e-5 {
        behind = behind.min((center.z + half_width) / d.z);
    }
    let behind = (behind - depth).max(0.01);
    let gap = 0.006 + pull;
    let thickness = |along: f32| 0.0065 + 0.006 * (along - gap).max(0.0); // of the cue, that far from the contact
    let over_cushion = (table.cushion_height as f32 + 0.004 + thickness(behind) - contact.y) / behind;
    let rail_at = behind + table.cushion_width as f32;
    let over_rail = (table.rail_height as f32 + 0.004 + thickness(rail_at) - contact.y) / rail_at;
    let elevation = over_cushion.max(over_rail).atan().clamp(0.07, 0.8);

    let axis = (d * -elevation.cos() + up * elevation.sin()).normalized();
    let x = up.cross(axis).normalized();
    let y = axis.cross(x);
    let tip = contact + axis * gap;
    let mut matrix = Mat4::IDENTITY;
    for (column, v) in [x, y, axis, tip].into_iter().enumerate() {
        matrix.set(0, column, v.x);
        matrix.set(1, column, v.y);
        matrix.set(2, column, v.z);
    }
    matrix
}

/// Adds a path to the lines of the aim: its first segments, as far along it as `reach`.
fn add_guides(guides: &mut Vec<Vec4>, points: &[V2], segments: usize, reach: f64) {
    let mut length = 0.0;
    for pair in points.windows(2).take(segments) {
        let (a, mut b) = (pair[0], pair[1]);
        let segment = (b - a).length();
        if segment < 1e-6 {
            continue;
        }
        let last = length + segment >= reach;
        if last {
            b = a + (b - a) * ((reach - length) / segment);
        }
        guides.push(vec4(a.x as f32, a.z as f32, b.x as f32, b.z as f32));
        length += segment;
        if last {
            break;
        }
    }
}

fn ball_color(ball: usize, russian: bool) -> ui::Color {
    match (russian, ball) {
        (true, 0) => rgb(232, 176, 84),
        (true, _) => rgb(236, 228, 206),
        (false, 0) => rgb(240, 238, 230),
        (false, _) => POOL_COLORS[(ball - 1) % 8],
    }
}

pub struct App {
    renderer: Renderer,
    painter: Painter,
    fonts: FontLibrary,
    sound: SoundBank,
    settings: Settings,
    language: Language,
    width: i32,
    height: i32,
    scale: f32,      // of the interface: 1 at 96 dots per inch
    font_scale: f32, // the scale the fonts were made for
    dirty: bool,     // something to draw since the last frame
    idle: bool,      // waiting for input: the time waited is not animation time
    full_screen: bool,
    maximized: bool,
    placement: Option<WindowPlacement>,
    last_frame: Instant,
    time: f32,

    // The game.
    game_type: GameType,
    table: &'static TableSpec,
    game: Match,
    sim: Simulation,  // the balls at rest between strokes
    live: Simulation, // the stroke being played
    events: Vec<Event>,
    heard: usize, // events already sounded
    shot: Shot,   // the stroke being played or about to be
    stage: Stage,
    mode: Mode,
    level: i32,
    theme: usize,
    aim_lines: AimLines,
    breaker: usize, // who breaks the next game
    random: Random,
    undo: Vec<Snapshot>,
    history: Vec<HistoryLine>,
    shots: u32,
    roll_clock: f32,
    over_clock: f32,
    view: TableView,

    // The aim.
    struck: usize,
    aim: V2,
    power: f32, // 0 to 1
    side: f32,
    vertical: f32,
    called: Option<usize>, // the pocket for the eight
    called_fixed: bool,    // chosen with a click, not by the aim
    prediction: Prediction,
    prediction_dirty: bool,
    pull: f32,   // the cue drawn back from the ball, metres
    charge: f32, // the power while the mouse draws the cue back

    // The stroke.
    stroke: Stroke,
    follow: f32,     // seconds since the cue met the ball
    strike_spot: V2, // where the struck ball was

    // The computer.
    computer: Worker<Shot>,
    think_clock: f32,
    computer_shot: Option<Shot>,
    presentation: Presentation,

    // The view and the input.
    camera: TableCamera,
    pointer: Pointer,
    modifiers: ModifiersState,
    gesture: Gesture,
    press_x: f32,
    press_y: f32,
    // The pointer when the camera last turned.
    drag_x: f32,
    drag_y: f32,
    aimed_from: (f32, f32), // the pointer when it last aimed
    turn_from: (f32, f32),  // the pointer when the turn began
    pointer_aims: bool,     // it has moved since, and the aim follows it
    grab_offset: V2,        // from the pointer to the middle of the ball carried
    hover_ball: Option<usize>,
    hover_pocket: Option<usize>,
    cursor_hand: bool,
    shown_cursor_hand: bool,

    // The interface.
    active_widget: i32,
    panel_visible: bool,
    panel_slide: f32,
    help_visible: bool,
    history_scroll: f32,
    follow_history: bool,
    banner_fade: f32,
    banner_time: f32, // seconds left to show it; below zero it stays
    banner_title: String,
    banner_detail: String,
    toasts: Vec<Toast>,

    // The window goes last: what was made in its OpenGL context is dropped before it.
    gl: GlWindow,
}

impl App {
    fn new(event_loop: &ActiveEventLoop) -> Result<App> {
        let mut settings = Settings::load();
        let language = settings.language;
        let gl = window::open(event_loop, tr(Str::Title, language), settings.window, settings.maximized)?;
        gfx::set_glsl_version(gl.version());

        let mut painter = Painter::new()?;
        let mut fonts = FontLibrary::new();
        let scale = gl.window.scale_factor() as f32;
        painter.set_fonts(widgets::build_fonts(&mut fonts, scale)?);
        gl.window.set_visible(true);
        let size = gl.window.inner_size();
        widgets::show_loading(&gl, &mut painter, tr(Str::Title, language));

        // The game left unfinished, if it is of the kind now chosen: a match, or practice.
        let theme = settings.theme as usize;
        let mode = Mode::ALL[settings.mode as usize];
        let practice = mode == Mode::Practice;
        let saved = rules::deserialize(&settings.game_state).filter(|(game, _)| game.practice == practice);
        let game_type = saved.as_ref().map_or(GameType::ALL[settings.game as usize], |(game, _)| game.game);
        let table = TableSpec::of(game_type.table());
        let renderer = Renderer::new(&themes()[theme], table, &mut fonts)?;
        let mut camera = TableCamera::new(table.width as f32, (table.length / 2.0 + table.cushion_width + table.rail_width) as f32);
        camera.set_mode(CameraMode::ALL[settings.camera as usize]);
        let mut sound = SoundBank::new();
        sound.enabled = settings.sound;
        let history = std::mem::take(&mut settings.history);
        let restored = saved.is_some();
        let (game, sim) = saved.unwrap_or_else(|| (Match::new(game_type, practice), Simulation::new(table)));

        let mut app = App {
            renderer,
            painter,
            fonts,
            sound,
            language,
            width: size.width as i32,
            height: size.height as i32,
            scale,
            font_scale: scale,
            dirty: true,
            idle: false,
            full_screen: false,
            maximized: settings.maximized,
            placement: settings.window,
            last_frame: Instant::now(),
            time: 0.0,
            game_type,
            table,
            game,
            live: sim.clone(),
            sim,
            events: Vec::new(),
            heard: 0,
            shot: Shot::default(),
            stage: Stage::Ready,
            mode,
            level: settings.level,
            theme,
            aim_lines: AimLines::ALL[settings.aim as usize],
            breaker: settings.breaker as usize,
            random: Random::from_entropy(),
            undo: Vec::new(),
            history: Vec::new(),
            shots: 0,
            roll_clock: 0.0,
            over_clock: 0.0,
            view: TableView::new(table),
            struck: 0,
            aim: v2(1.0, 0.0),
            power: 0.4,
            side: 0.0,
            vertical: 0.0,
            called: None,
            called_fixed: false,
            prediction: Prediction::default(),
            prediction_dirty: true,
            pull: 0.0,
            charge: 0.0,
            stroke: Stroke::default(),
            follow: 10.0,
            strike_spot: V2::default(),
            computer: Worker::default(),
            think_clock: 0.0,
            computer_shot: None,
            presentation: Presentation::default(),
            camera,
            pointer: Pointer::default(),
            modifiers: ModifiersState::empty(),
            gesture: Gesture::None,
            press_x: 0.0,
            press_y: 0.0,
            drag_x: 0.0,
            drag_y: 0.0,
            aimed_from: (-1.0, -1.0),
            turn_from: (-1.0, -1.0),
            pointer_aims: false,
            grab_offset: V2::default(),
            hover_ball: None,
            hover_pocket: None,
            cursor_hand: false,
            shown_cursor_hand: false,
            active_widget: 0,
            panel_visible: settings.panel,
            panel_slide: if settings.panel { 1.0 } else { 0.0 },
            help_visible: false,
            history_scroll: 0.0,
            follow_history: true,
            banner_fade: 0.0,
            banner_time: 0.0,
            banner_title: String::new(),
            banner_detail: String::new(),
            toasts: Vec::new(),
            settings,
            gl,
        };
        app.track_placement();

        if restored {
            // The history of the game, as far as it was kept.
            for line in history.split('|') {
                let mut characters = line.chars();
                if let Some(kind) = characters.next().and_then(HistoryKind::from_digit) {
                    if !characters.as_str().is_empty() {
                        app.history.push(HistoryLine { text: characters.as_str().to_owned(), kind });
                    }
                }
            }
            app.view.reset(&app.sim, false);
            app.start_turn();
            app.follow_aim(true);
        } else {
            app.new_game();
        }
        Ok(app)
    }

    fn frame(&mut self) -> Result<()> {
        let Some(seconds) = self.begin_frame()? else { return Ok(()) };
        self.renderer.resize(self.width, self.height)?;

        // The balls roll on in real time even when frames are slow; other animations are kept from jumping.
        if self.stage == Stage::Rolling {
            self.update_rolling(seconds);
        }
        self.update(seconds.min(0.1));
        let scene = self.build_scene();
        self.renderer.render(&scene);

        self.cursor_hand = false;
        self.painter.begin(self.width, self.height);
        self.draw_interface();
        self.painter.flush();
        self.handle_table_pointer();

        self.end_frame();
        Ok(())
    }

    fn update(&mut self, seconds: f32) {
        let space = self.slide_panel(seconds);
        self.camera.set_space(space);

        match self.stage {
            Stage::Thinking | Stage::Presenting => self.update_computer(seconds),
            Stage::Stroke => self.update_stroke(seconds),
            Stage::Over => {
                self.over_clock += seconds;
                if self.mode == Mode::Demo && self.over_clock > 6.0 {
                    self.new_game();
                }
            }
            Stage::Ready | Stage::Rolling => {}
        }
        // The cue settles back to the ball when no stroke draws it.
        if self.stage == Stage::Ready && self.gesture != Gesture::Strike {
            self.pull *= (-seconds * 14.0).exp();
            if self.pull < 1e-4 {
                self.pull = 0.0;
            }
        }
        self.follow += seconds;
        let shown = if self.stage == Stage::Rolling { &self.live } else { &self.sim };
        self.view.update(shown, seconds);
        self.update_prediction();
        self.camera.update(seconds);

        self.age_toasts(seconds);
        let banner_target = self.banner_target();
        if self.banner_time > 0.0 {
            self.banner_time = (self.banner_time - seconds).max(0.0);
        }
        self.banner_fade += (banner_target - self.banner_fade) * (1.0 - (-seconds * 7.0).exp());
        if (banner_target - self.banner_fade).abs() < 0.002 {
            self.banner_fade = banner_target;
        }
    }

    /// How much of the banner is to be seen: all of it while it has time left or stays, then none.
    fn banner_target(&self) -> f32 {
        if self.banner_time != 0.0 { 1.0 } else { 0.0 }
    }

    fn needs_animation(&self) -> bool {
        let panel_target = if self.panel_visible { 1.0 } else { 0.0 };
        matches!(self.stage, Stage::Thinking | Stage::Presenting | Stage::Stroke | Stage::Rolling)
            || (self.stage == Stage::Over && self.mode == Mode::Demo)
            || self.camera.moving()
            || self.view.animating()
            || !self.toasts.is_empty()
            || self.banner_time > 0.0
            || self.banner_fade != self.banner_target()
            || (self.panel_slide - panel_target).abs() > 0.001
            || self.follow < FOLLOW_TIME
            || (self.pull > 0.0 && self.gesture != Gesture::Strike)
    }

    fn build_scene(&self) -> Scene {
        let aspect = self.width as f32 / (self.height as f32).max(1.0);
        let (sim, table) = (self.shown(), self.table);
        let radius = table.ball_radius as f32;
        let aiming = !self.game.over() && (self.aiming() || matches!(self.stage, Stage::Presenting | Stage::Stroke));
        let placing = self.stage == Stage::Presenting && self.shot.place.is_some() && self.presentation.clock < PLACE_TIME;
        let cue_ready = aiming && !placing && sim.balls[self.struck].on_table;

        // The glow at the rims: the ball in hand, the ball chosen to strike, the ball the aim meets.
        let mut highlight = [0.0f32; MAX_BALLS];
        if aiming {
            if self.game.in_hand != InHand::None && self.stage != Stage::Stroke {
                highlight[0] = if self.gesture == Gesture::PlaceBall || self.hover_ball == Some(0) { 1.0 } else { 0.55 };
            }
            if self.game_type == GameType::Americanka && !self.game.break_shot {
                highlight[self.struck] = 0.7;
                if let Some(ball) = self.hover_ball.filter(|ball| *ball != self.struck) {
                    highlight[ball] = highlight[ball].max(0.4);
                }
            }
            if let Some(hit) = self.prediction.hit.filter(|_| self.aim_lines != AimLines::Off && !placing) {
                highlight[hit] = highlight[hit].max(0.35);
            }
        }
        let mut balls = Vec::new();
        self.view.add_balls(sim, &highlight, &mut balls);

        // The lines of the aim and the ghost ball where the struck ball meets another.
        let mut guides = Vec::new();
        let mut guide_strength = 0.0;
        if cue_ready && self.aim_lines != AimLines::Off {
            let full = self.aim_lines == AimLines::Full;
            let scale = table.length / 2.54;
            let prediction = &self.prediction;
            add_guides(&mut guides, &prediction.path, if full { 8 } else { 3 }, if full { 3.0 } else { 1.0 } * scale);
            if prediction.hit.is_some() {
                // Into a rack the lines after the contact would say little.
                if !self.game.break_shot {
                    add_guides(&mut guides, &prediction.object, if full { 4 } else { 1 }, if full { 1.6 } else { 0.14 } * scale);
                    if full {
                        add_guides(&mut guides, &prediction.after, 4, 0.6 * scale);
                    }
                }
                let at = vec3(prediction.contact.x as f32, radius, prediction.contact.z as f32);
                let model = ball_matrix(at, &Quat::default(), radius);
                balls.push(BallDraw { model, number: self.struck, russian: table.kind == TableKind::Pyramid, opacity: 0.3, highlight: 0.0, ground: 0.0 });
            }
            guide_strength = match self.stage {
                Stage::Stroke => 0.6,
                Stage::Presenting => 0.75,
                _ => 1.0,
            };
        }

        let cue = if cue_ready {
            let pull = if self.gesture == Gesture::Strike { pull_for(self.charge) } else { self.pull };
            Some(cue_matrix(table, self.view.position(sim, self.struck), self.aim, self.side, self.vertical, pull))
        } else if self.stage == Stage::Rolling && self.follow < FOLLOW_TIME {
            // It goes on a little through where the ball was.
            let through = -(self.follow * 0.5).min(0.045) * (0.4 + self.power_for(self.shot.speed));
            let at = vec3(self.strike_spot.x as f32, radius, self.strike_spot.z as f32);
            Some(cue_matrix(table, at, self.shot.direction, self.shot.side as f32, self.shot.vertical as f32, through))
        } else {
            None
        };

        // The pocket called for the eight, or the one under the pointer.
        let mut pocket_mark = Vec4::default();
        if let Some(pocket) = self.hover_pocket.or(self.called).filter(|_| aiming && self.on_eight()) {
            let hole = &table.pockets[pocket];
            let strength = if self.hover_pocket.is_some() && self.hover_pocket != self.called { 0.55 } else { 1.0 };
            pocket_mark = vec4(hole.hole.x as f32, hole.hole.z as f32, hole.cup_radius as f32 + 0.006, strength);
        }

        Scene {
            view: self.camera.view(),
            projection: self.camera.projection(aspect),
            eye: self.camera.eye(),
            time: self.time,
            balls,
            cue,
            guides,
            guide_strength,
            show_kitchen: aiming && self.game.in_hand == InHand::Kitchen,
            pocket_mark,
            panels: self.frosted_panels(),
        }
    }

    // The game ---------------------------------------------------------------------------------------

    /// The balls to show: those of the stroke being played, or those at rest.
    fn shown(&self) -> &Simulation {
        if self.stage == Stage::Rolling { &self.live } else { &self.sim }
    }

    fn is_human(&self, player: usize) -> bool {
        match self.mode {
            Mode::VsComputer => player == 0,
            Mode::Demo => false,
            Mode::TwoPlayers | Mode::Practice => true,
        }
    }

    fn human_to_shoot(&self) -> bool {
        !self.game.over() && self.is_human(self.game.to_play)
    }

    /// A person is taking aim.
    fn aiming(&self) -> bool {
        self.stage == Stage::Ready && self.human_to_shoot() && self.game.may_strike(&self.sim, self.struck)
    }

    /// The player to shoot is on the eight.
    fn on_eight(&self) -> bool {
        self.game.on_eight(&self.sim, self.game.to_play)
    }

    fn setup_table(&mut self, kind: TableKind) {
        let table = TableSpec::of(kind);
        self.table = table;
        self.sim = Simulation::new(table);
        self.live = Simulation::new(table);
        self.renderer.set_table(table);
        self.camera.set_table(table.width as f32, (table.length / 2.0 + table.cushion_width + table.rail_width) as f32);
    }

    fn new_game(&mut self) {
        self.stop_computer();
        let kind = self.game_type.table();
        if self.table.kind != kind {
            self.setup_table(kind);
        }
        let practice = self.mode == Mode::Practice;
        self.game = Match::new(self.game_type, practice);
        if !practice {
            self.game.to_play = self.breaker;
            self.breaker = 1 - self.breaker;
        }
        rules::rack(self.game_type, &mut self.sim, &mut self.random);
        self.undo.clear();
        self.history.clear();
        self.shots = 0;
        self.over_clock = 0.0;
        self.gesture = Gesture::None;
        self.view.reset(&self.sim, true);
        self.sound.play_at(Effect::Rack, 0.7, 0.0, 1.0);

        let first = self.game.to_play;
        let detail = match self.mode {
            Mode::Practice => self.t(Str::Practice).to_owned(),
            Mode::VsComputer => self.t(if first == 0 { Str::BreakYou } else { Str::BreakComputer }).to_owned(),
            Mode::TwoPlayers => fill(self.t(Str::BreakPlayer), &[&(first + 1)]),
            Mode::Demo => fill(self.t(Str::BreakComputerN), &[&(first + 1)]),
        };
        self.show_banner(self.t(game_name(self.game_type)).to_owned(), detail, 2.6);
        self.start_turn();
        self.follow_aim(true);
        self.save();
    }

    fn start_turn(&mut self) {
        // The aim suggested for the turn stays until the pointer is moved.
        self.pointer_aims = false;
        self.turn_from = (self.pointer.x, self.pointer.y);
        self.called = None;
        self.called_fixed = false;
        (self.side, self.vertical) = (0.0, 0.0);
        (self.pull, self.charge) = (0.0, 0.0);
        if matches!(self.gesture, Gesture::Strike | Gesture::PlaceBall) {
            self.gesture = Gesture::None;
        }
        self.prediction_dirty = true;
        if self.game.over() {
            self.stage = Stage::Over;
            return;
        }
        self.default_aim();
        self.follow_aim(false);
        if self.is_human(self.game.to_play) {
            self.stage = Stage::Ready;
            return;
        }
        self.stage = Stage::Thinking;
        self.think_clock = 0.0;
        self.computer_shot = None;
        let (position, game, level, seed) = (self.sim.clone(), self.game.clone(), self.level, self.random.next_u64());
        self.computer.start(move |stop| ai::choose(&position, &game, level, seed, stop));
    }

    /// Points the cue at the easiest pot there is, or else at the nearest ball that may be hit.
    fn default_aim(&mut self) {
        let (sim, game) = (&self.sim, &self.game);
        self.struck = 0;
        if self.power < 0.05 {
            self.power = 0.4;
        }
        if game.break_shot {
            self.aim = (self.table.foot_spot() - sim.balls[0].p).normalized();
            self.power = 0.92;
            return;
        }
        let strikers: Vec<usize> = if self.game_type == GameType::Americanka { (0..sim.count).collect() } else { vec![0] };
        // In practice any ball may go, the eight too.
        let targets = if game.practice { (0..sim.count).filter(|ball| sim.balls[*ball].on_table).collect() } else { game.targets(sim, game.to_play) };
        let mut best = None::<f64>;
        for struck in strikers.into_iter().filter(|ball| game.may_strike(sim, *ball)) {
            for &target in targets.iter().filter(|target| **target != struck) {
                for pocket in 0..self.table.pockets.len() {
                    if let Some((direction, chance)) = ai::line(sim, struck, target, pocket) {
                        if best.is_none_or(|most| chance > most) {
                            best = Some(chance);
                            self.struck = struck;
                            self.aim = direction;
                        }
                    }
                }
            }
        }
        if best.is_some() {
            return;
        }
        let from = sim.balls[self.struck].p;
        let nearest = targets
            .into_iter()
            .filter(|target| *target != self.struck)
            .map(|target| sim.balls[target].p - from)
            .min_by(|a, b| a.length().total_cmp(&b.length()));
        if let Some(to) = nearest {
            self.aim = to.normalized();
        }
    }

    /// The speed the cue gives a ball at a power from 0 to 1: finer at the soft end.
    fn speed_for(&self, power: f32) -> f64 {
        let p = f64::from(power.clamp(0.0, 1.0));
        shot::max_speed(self.table.kind) * (0.08 * p + 0.92 * p * p)
    }

    fn power_for(&self, speed: f64) -> f32 {
        let share = (speed / shot::max_speed(self.table.kind)).clamp(0.0, 1.0);
        ((-0.08 + (0.0064 + 4.0 * 0.92 * share).sqrt()) / (2.0 * 0.92)) as f32
    }

    /// The stroke as it is aimed.
    fn make_shot(&self) -> Shot {
        Shot {
            struck: self.struck,
            direction: self.aim,
            speed: self.speed_for(self.power),
            side: self.side.into(),
            vertical: self.vertical.into(),
            called_pocket: self.called.filter(|_| self.on_eight()),
            place: None,
        }
    }

    /// Strikes as the cue is aimed.
    fn shoot_as_aimed(&mut self, backswing: bool) {
        // The lines of the aim and the pocket called for the eight are those of the aim as it is now, even when it
        // has turned since the last frame.
        self.update_prediction();
        self.shoot(self.make_shot(), backswing);
    }

    /// Starts the cue's stroke: from where it is drawn back, or first drawing it back.
    fn shoot(&mut self, shot: Shot, backswing: bool) {
        self.shot = shot;
        self.stage = Stage::Stroke;
        let power = self.power_for(shot.speed);
        let forward = (0.14 - 0.09 * power).clamp(0.05, 0.14);
        self.stroke = if backswing {
            Stroke { clock: 0.0, from: self.pull, to: pull_for(power), back: 0.42, hold: 0.16, forward }
        } else {
            Stroke { clock: 0.0, from: self.pull, to: self.pull, back: 0.0, hold: 0.0, forward }
        };
        self.gesture = Gesture::None;
    }

    fn update_stroke(&mut self, seconds: f32) {
        self.stroke.clock += seconds;
        let Stroke { clock, from, to, back, hold, forward } = self.stroke;
        if clock < back {
            self.pull = lerp(from, to, smooth_step(0.0, 1.0, clock / back));
        } else if clock < back + hold {
            self.pull = to;
        } else {
            let driven = (clock - back - hold) / forward;
            if driven < 1.0 {
                self.pull = to * (1.0 - driven * driven);
            } else {
                self.pull = 0.0;
                self.strike();
            }
        }
    }

    /// The cue meets the ball: the balls are played out from here, frame by frame.
    fn strike(&mut self) {
        self.undo.push(Snapshot { game: self.game.clone(), sim: self.sim.clone(), history: self.history.len(), shots: self.shots });
        if self.undo.len() > 400 {
            self.undo.remove(0);
        }
        self.live = self.sim.clone();
        self.live.turn_balls = true;
        self.live.time = 0.0;
        self.events.clear();
        self.heard = 0;
        self.strike_spot = self.sim.balls[self.shot.struck].p;
        self.live.shoot(&self.shot);
        self.stage = Stage::Rolling;
        self.roll_clock = 0.0;
        self.follow = 0.0;
        let power = self.power_for(self.shot.speed);
        let pan = self.pan_at(self.strike_spot);
        self.sound.play_at(Effect::Cue, 0.3 + 0.7 * power, pan, 0.94 + 0.12 * power);
        self.camera.lift();
    }

    /// Where between the left and the right a ball at a place on the table is heard.
    fn pan_at(&self, p: V2) -> f32 {
        let point = vec3(p.x as f32, self.table.ball_radius as f32, p.z as f32);
        let (width, height) = (self.width as f32, self.height as f32);
        self.camera.to_screen(point, width, height).map_or(0.0, |screen| ((screen.x / width.max(1.0) * 2.0 - 1.0) * 0.7).clamp(-0.8, 0.8))
    }

    fn update_rolling(&mut self, seconds: f32) {
        self.roll_clock += seconds;
        self.live.advance(seconds.into(), Some(&mut self.events));
        // What the balls did since the last frame; of a crowd at once the first few are heard, the loudest.
        let pyramid = self.table.kind == TableKind::Pyramid;
        for index in self.heard..self.events.len().min(self.heard + 8) {
            let event = self.events[index];
            let pan = self.pan_at(self.live.balls[event.ball].p);
            let speed = event.speed as f32;
            let pitch = self.random.between(0.94, 1.07) as f32;
            match event.kind {
                EventKind::Ball(_) => self.sound.play_at(Effect::Ball, (speed / 2.6).clamp(0.03, 1.0), pan, pitch * if pyramid { 0.88 } else { 1.0 }),
                EventKind::Cushion => self.sound.play_at(Effect::Cushion, (speed / 3.0).clamp(0.03, 0.9), pan, pitch),
                EventKind::Pocket(_) => {
                    self.sound.play_at(if pyramid { Effect::Net } else { Effect::Pocket }, (0.45 + speed / 4.0).clamp(0.4, 1.0), pan, pitch);
                }
            }
        }
        self.heard = self.events.len();
        if !self.live.moving() || self.roll_clock > 60.0 {
            self.finish_shot();
        }
    }

    fn finish_shot(&mut self) {
        // Anything still creeping after a minute is stopped where it is.
        let count = self.live.count;
        for ball in &mut self.live.balls[..count] {
            (ball.v, ball.w) = (V2::default(), V3::default());
        }
        let shooter = self.game.to_play;
        let record = ShotRecord::new(self.shot.struck, &self.events, self.shot.called_pocket);
        let verdict = rules::judge(&mut self.game, &mut self.live, &record);
        self.sim = self.live.clone();
        self.sim.time = 0.0;
        self.shots += 1;
        self.log_shot(shooter, &record, &verdict);

        let foul = verdict.foul.map(|foul| fill(self.t(Str::Foul), &[&self.t(foul_name(foul))]));
        if let Some(news) = foul.as_deref().filter(|_| !self.game.practice) {
            self.show_toast(news);
            if !self.game.over() {
                self.sound.play_at(Effect::Foul, 0.8, 0.0, 1.0);
            }
        } else if let Some(news) = group_news(verdict.assigned) {
            self.show_toast(fill(self.t(news), &[&self.name(shooter)]));
        }

        if self.game.over() {
            self.stage = Stage::Over;
            self.over_clock = 0.0;
            let detail = if self.game_type == GameType::Americanka && !self.game.practice {
                format!("{} : {}", self.game.score(0), self.game.score(1))
            } else if let Some(foul) = foul {
                foul
            } else if self.game.practice {
                fill(self.t(Str::Shots), &[&self.shots])
            } else {
                String::new()
            };
            self.show_banner(self.winner_title(), detail, -1.0);
            self.sound.play_at(Effect::Win, 0.9, 0.0, 1.0);
            self.gesture = Gesture::None;
        } else {
            self.start_turn();
        }
        self.save();
    }

    fn undo(&mut self) {
        if self.undo.is_empty() || self.mode == Mode::Demo {
            self.show_toast(self.t(Str::NothingToUndo));
            return;
        }
        self.stop_computer();
        // Back to the last stroke a person played, past the computer's since.
        while self.undo.len() > 1 && self.undo.last().is_some_and(|snapshot| !self.is_human(snapshot.game.to_play)) {
            self.undo.pop();
        }
        let Some(snapshot) = self.undo.pop() else { return };
        self.game = snapshot.game;
        self.sim = snapshot.sim;
        self.history.truncate(snapshot.history);
        self.shots = snapshot.shots;
        self.view.reset(&self.sim, false);
        self.banner_time = 0.0;
        self.gesture = Gesture::None;
        self.start_turn();
        self.save();
    }

    fn stop_computer(&mut self) {
        self.computer.cancel();
        self.computer_shot = None;
        // A ball it was putting down goes back where it was.
        if self.stage == Stage::Presenting && self.shot.place.is_some() {
            self.sim.balls[0].p = self.presentation.spot;
        }
        if matches!(self.stage, Stage::Thinking | Stage::Presenting) {
            self.stage = Stage::Ready;
        }
    }

    fn update_computer(&mut self, seconds: f32) {
        if self.stage == Stage::Thinking {
            self.think_clock += seconds;
            if let Some(shot) = self.computer.take() {
                self.computer_shot = Some(shot);
            }
            if self.think_clock < MIN_THINK {
                return;
            }
            let Some(shot) = self.computer_shot.take() else { return };
            self.shot = shot;
            self.stage = Stage::Presenting;
            self.presentation =
                Presentation { clock: 0.0, spot: self.sim.balls[0].p, aim: self.aim, power: self.power, side: self.side, vertical: self.vertical };
            self.struck = shot.struck;
            self.called = shot.called_pocket;
            self.prediction_dirty = true;
            return;
        }

        // It puts the ball down, turns the cue to its line and sets the spin and the power, then strikes.
        self.presentation.clock += seconds;
        let Presentation { clock, spot, aim, power, side, vertical } = self.presentation;
        let shot = self.shot;
        let mut place_time = 0.0;
        if let Some(place) = shot.place {
            place_time = PLACE_TIME;
            let placing = clock < place_time;
            self.sim.balls[0].p = if placing { spot + (place - spot) * f64::from(smooth_step(0.0, 1.0, clock / place_time)) } else { place };
            if placing {
                return;
            }
        }
        let from = angle_of(aim);
        let turn = angle_of(shot.direction) - from;
        let turn = turn - TAU * (turn / TAU).round(); // the short way round
        let aim_time = 0.3 + 0.5 * (turn.abs() / 1.6).min(1.0) as f32;
        let t = smooth_step(0.0, 1.0, (clock - place_time) / aim_time);
        let (sin, cos) = (from + turn * f64::from(t)).sin_cos();
        self.aim = v2(cos, sin);
        self.power = lerp(power, self.power_for(shot.speed), t);
        self.side = lerp(side, shot.side as f32, t);
        self.vertical = lerp(vertical, shot.vertical as f32, t);
        self.prediction_dirty = true;
        self.follow_aim(false);
        if clock >= place_time + aim_time + 0.25 {
            self.aim = shot.direction.normalized();
            self.shoot(shot, true);
        }
    }

    fn update_prediction(&mut self) {
        let showing = (self.stage == Stage::Ready && !self.game.over()) || self.stage == Stage::Presenting;
        if !showing || !self.prediction_dirty {
            return;
        }
        self.prediction_dirty = false;
        if !self.sim.balls[self.struck].on_table {
            self.prediction = Prediction::default();
            return;
        }
        let scale = self.table.length / 2.54;
        self.prediction = prediction::predict(&self.sim, &self.make_shot(), 0.6 * scale, 1.6 * scale);
        // The pocket for the eight: where the aim sends it, unless one was chosen.
        if self.on_eight() && !self.called_fixed && self.stage == Stage::Ready {
            let prediction = &self.prediction;
            self.called = match (prediction.hit, prediction.object.as_slice()) {
                (Some(8), [start, next, ..]) => prediction.object_pocket.or_else(|| prediction::pocket_along(self.table, *start, *next - *start)),
                _ => None,
            };
        }
    }

    fn turn_aim(&mut self, radians: f64) {
        self.aim = rotate(self.aim, radians).normalized();
        self.prediction_dirty = true;
        self.follow_aim(false);
    }

    /// The view from behind the ball goes where the aim does; `instant` without easing there.
    fn follow_aim(&mut self, instant: bool) {
        let ball = self.view.position(&self.sim, self.struck);
        self.camera.follow(ball, vec2(self.aim.x as f32, self.aim.z as f32), instant);
    }

    fn set_game(&mut self, game: GameType) {
        self.game_type = game;
        self.new_game();
    }

    fn set_mode(&mut self, mode: Mode) {
        let practice_changes = (mode == Mode::Practice) != (self.mode == Mode::Practice);
        self.mode = mode;
        if practice_changes {
            self.new_game();
            return;
        }
        // The turn passes between a person and the computer.
        let human = self.is_human(self.game.to_play);
        if matches!(self.stage, Stage::Thinking | Stage::Presenting) && human {
            self.stop_computer();
            self.start_turn();
        } else if self.stage == Stage::Ready && !human {
            self.start_turn();
        }
        self.save();
    }

    fn set_level(&mut self, level: i32) {
        self.level = level.clamp(1, 5);
        self.save();
    }

    fn set_theme(&mut self, theme: i32) {
        self.theme = theme.rem_euclid(THEME_COUNT as i32) as usize;
        self.renderer.set_theme(self.theme());
        self.save();
    }

    fn set_aim_lines(&mut self, lines: AimLines) {
        self.aim_lines = lines;
        self.prediction_dirty = true;
        self.save();
    }

    fn set_camera(&mut self, mode: CameraMode) {
        self.camera.set_mode(mode);
        self.follow_aim(false);
        self.save();
    }

    /// Where the cue strikes the ball, from its middle: no farther out than it may.
    fn set_spin(&mut self, side: f32, vertical: f32) {
        let length = side.hypot(vertical);
        let fit = if length > MAX_SPIN { MAX_SPIN / length } else { 1.0 };
        let settle = |offset: f32| if offset.abs() < 1e-3 { 0.0 } else { offset };
        self.side = settle(side * fit);
        self.vertical = settle(vertical * fit);
        self.prediction_dirty = true;
    }

    fn set_power(&mut self, power: f32) {
        self.power = power.clamp(0.02, 1.0);
        self.prediction_dirty = true;
    }

    fn save(&mut self) {
        self.settings.theme = self.theme as i32;
        self.settings.level = self.level;
        self.settings.mode = self.mode as i32;
        self.settings.game = self.game_type as i32;
        self.settings.aim = self.aim_lines as i32;
        self.settings.camera = self.camera.mode() as i32;
        self.settings.breaker = self.breaker as i32;
        self.settings.sound = self.sound.enabled;
        self.settings.panel = self.panel_visible;
        self.settings.language = self.language;
        self.settings.game_state = if self.sim.count > 0 { rules::serialize(&self.game, &self.sim) } else { String::new() };
        // The history goes with the game, as far back as it is likely to be read.
        let recent = &self.history[self.history.len().saturating_sub(60)..];
        self.settings.history = recent.iter().map(|line| format!("{}{}", line.kind as u8, line.text)).collect::<Vec<_>>().join("|");
        self.settings.window = self.placement;
        self.settings.maximized = self.maximized;
        self.settings.save();
    }

    fn toggle_language(&mut self) {
        self.language = self.language.other();
        self.gl.window.set_title(self.t(Str::Title));
        self.save();
    }

    fn add_history(&mut self, text: String, kind: HistoryKind) {
        self.history.push(HistoryLine { text, kind });
        self.follow_history = true;
    }

    /// Writes a stroke into the history: what went in or the foul, and what the rules made of it.
    fn log_shot(&mut self, shooter: usize, record: &ShotRecord, verdict: &Verdict) {
        let name = self.name(shooter);
        if let Some(foul) = verdict.foul.filter(|_| !self.game.practice) {
            self.add_history(fill(self.t(Str::LogFoul), &[&name, &self.t(foul_name(foul))]), HistoryKind::Foul);
        } else {
            // The cue ball going in is told of only where it scores.
            let scores = |ball: usize| ball != 0 || self.game_type == GameType::Americanka;
            let potted: Vec<String> = record.pocketed.iter().filter(|(ball, _)| scores(*ball)).map(|(ball, _)| self.ball_name(*ball)).collect();
            let text = match potted.len() {
                0 => fill(self.t(Str::LogNothing), &[&name]),
                1 => fill(self.t(Str::LogPotted), &[&name, &potted[0]]),
                _ => fill(self.t(Str::LogPottedMany), &[&name, &potted.join(", ")]),
            };
            self.add_history(text, HistoryKind::Stroke);
        }
        if let Some(news) = group_news(verdict.assigned) {
            self.add_history(fill(self.t(news), &[&name]), HistoryKind::Stroke);
        }
        if !verdict.respot.is_empty() {
            let balls: Vec<String> = verdict.respot.iter().map(|ball| self.ball_name(*ball)).collect();
            self.add_history(fill(self.t(Str::LogBack), &[&balls.join(", ")]), HistoryKind::Foul);
        }
        if let Some(winner) = self.game.winner {
            self.add_history(fill(self.t(Str::LogWin), &[&self.name(winner)]), HistoryKind::End);
        }
    }

    // Input ------------------------------------------------------------------------------------------

    /// The ray from the eye through the pointer: its origin and direction.
    fn pointer_ray(&self) -> Option<(Vec3, Vec3)> {
        let inside = self.pointer.x >= 0.0 && self.pointer.y >= 0.0;
        inside.then(|| self.camera.ray(self.pointer.x, self.pointer.y, self.width as f32, self.height as f32))
    }

    /// The point under the pointer at a height over the cloth.
    fn pointer_on_plane(&self, height: f32) -> Option<V2> {
        let (origin, direction) = self.pointer_ray()?;
        if direction.y > -1e-4 {
            return None;
        }
        let distance = (height - origin.y) / direction.y;
        let p = origin + direction * distance;
        (distance >= 0.0).then(|| v2(p.x.into(), p.z.into()))
    }

    /// The ball under the pointer, or just beside it: the nearest to the eye.
    fn ball_under_pointer(&self) -> Option<usize> {
        let (origin, direction) = self.pointer_ray()?;
        let reach = self.table.ball_radius as f32 * 1.3;
        let distance = |ball: usize| {
            let offset = origin - self.view.position(&self.sim, ball);
            let b = offset.dot(direction);
            let discriminant = b * b - (offset.dot(offset) - reach * reach);
            let distance = -b - discriminant.max(0.0).sqrt();
            (discriminant >= 0.0 && distance > 0.0).then_some((distance, ball))
        };
        let on_table = (0..self.sim.count).filter(|ball| self.sim.balls[*ball].on_table);
        on_table.filter_map(distance).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, ball)| ball)
    }

    fn pocket_under_pointer(&self) -> Option<usize> {
        let p = self.pointer_on_plane(0.0)?;
        self.table.pockets.iter().position(|pocket| (p - pocket.hole).length() < pocket.cup_radius * 1.35)
    }

    /// The ball in hand where the pointer wants it, or as near as it may go: on the cloth, clear of the other
    /// balls, and behind the head string when it must be.
    fn place_cue_ball(&mut self, mut wanted: V2) {
        let table = self.table;
        let radius = table.ball_radius;
        if self.game.in_hand == InHand::Kitchen {
            wanted.x = wanted.x.min(table.head_string() - 0.002);
        }
        wanted.x = wanted.x.clamp(-table.length / 2.0 + radius, table.length / 2.0 - radius);
        wanted.z = wanted.z.clamp(-table.width / 2.0 + radius, table.width / 2.0 - radius);
        let free = |p: V2| self.sim.free_spot(p, Some(0));
        let mut p = self.sim.balls[0].p;
        if free(wanted) {
            p = wanted;
        } else if free(p) {
            // As far toward it as there is room.
            let mut taken = wanted;
            for _ in 0..16 {
                let middle = (p + taken) * 0.5;
                if free(middle) {
                    p = middle;
                } else {
                    taken = middle;
                }
            }
        }
        self.sim.balls[0] = Ball { p, v: V2::default(), w: V3::default(), ..self.sim.balls[0] };
        self.prediction_dirty = true;
    }

    fn handle_table_pointer(&mut self) {
        let scale = self.scale;
        let (x, y) = (self.pointer.x, self.pointer.y);
        let blocked = self.pointer.consumed || self.help_visible;
        let inside = x >= 0.0 && y >= 0.0 && x < self.width as f32 && y < self.height as f32;
        let aiming = self.aiming();
        let radius = self.table.ball_radius as f32;

        // What is under the pointer: the ball in hand to pick up, a ball to strike with, a pocket to call.
        let hover = (self.hover_ball, self.hover_pocket);
        let looking = inside && !blocked && aiming && matches!(self.gesture, Gesture::None | Gesture::Strike);
        self.hover_ball = if looking { self.ball_under_pointer() } else { None };
        self.hover_pocket = if looking && self.hover_ball.is_none() && self.on_eight() { self.pocket_under_pointer() } else { None };
        if (self.hover_ball, self.hover_pocket) != hover {
            self.dirty = true;
        }
        let grabbable = aiming && self.game.in_hand != InHand::None && self.hover_ball == Some(0);
        let free_choice = aiming && self.game_type == GameType::Americanka && !self.game.break_shot;
        let pickable = self.hover_ball.filter(|ball| free_choice && *ball != self.struck);
        if grabbable || pickable.is_some() || self.hover_pocket.is_some() || self.gesture == Gesture::PlaceBall {
            self.cursor_hand = true;
        }

        if !blocked && self.pointer.left_pressed && self.gesture == Gesture::None {
            (self.press_x, self.press_y) = (x, y);
            (self.drag_x, self.drag_y) = (x, y);
            if grabbable {
                self.gesture = Gesture::PlaceBall;
                self.grab_offset = self.pointer_on_plane(radius).map_or(V2::default(), |p| self.sim.balls[0].p - p);
            } else if aiming {
                self.gesture = Gesture::Strike;
                self.charge = 0.0;
            } else {
                self.gesture = Gesture::TurnCamera;
            }
        }
        if !blocked && self.pointer.right_pressed {
            if self.gesture == Gesture::Strike {
                // A right click while drawing the cue back takes the stroke back.
                self.charge = 0.0;
                self.gesture = Gesture::None;
            }
            if self.gesture == Gesture::None {
                self.gesture = Gesture::TurnCamera;
                (self.press_x, self.press_y) = (x, y);
                (self.drag_x, self.drag_y) = (x, y);
            }
        }

        let travel = (x - self.press_x).hypot(y - self.press_y);
        match self.gesture {
            Gesture::PlaceBall => {
                if let Some(p) = self.pointer_on_plane(radius) {
                    self.place_cue_ball(p + self.grab_offset);
                }
            }
            Gesture::Strike => self.charge = ((travel - 4.0 * scale) / (FULL_PULL * scale)).clamp(0.0, 1.0),
            Gesture::TurnCamera => {
                self.camera.rotate(-(x - self.drag_x) * 0.0055 / scale, (y - self.drag_y) * 0.0045 / scale);
                (self.drag_x, self.drag_y) = (x, y);
            }
            Gesture::None => {}
        }

        if self.pointer.left_released {
            match self.gesture {
                Gesture::Strike => {
                    if travel < 5.0 * scale {
                        // A click: a ball to strike with, or the pocket for the eight.
                        if let Some(ball) = pickable.filter(|ball| self.game.may_strike(&self.sim, *ball)) {
                            self.struck = ball;
                            self.prediction_dirty = true;
                            self.follow_aim(false);
                            self.sound.play(Effect::Click);
                        } else if let Some(pocket) = self.hover_pocket {
                            // A second click on the pocket chosen leaves the choice to the aim again.
                            self.called_fixed = !(self.called_fixed && self.called == Some(pocket));
                            self.called = Some(pocket);
                            self.prediction_dirty = true;
                            self.sound.play(Effect::Click);
                        }
                    } else if self.charge >= 0.03 {
                        self.set_power(self.charge);
                        self.pull = pull_for(self.charge);
                        self.shoot_as_aimed(false);
                    }
                    self.charge = 0.0;
                    self.gesture = Gesture::None;
                }
                Gesture::PlaceBall => {
                    self.gesture = Gesture::None;
                    self.follow_aim(false);
                }
                Gesture::TurnCamera if !self.pointer.right_down => self.gesture = Gesture::None,
                Gesture::TurnCamera | Gesture::None => {}
            }
        }
        if self.pointer.right_released && self.gesture == Gesture::TurnCamera && !self.pointer.left_down {
            self.gesture = Gesture::None;
        }

        // With no button held the aim follows the pointer: to the point under it, or with Shift turned finely; but
        // not before the pointer has been moved in this turn.
        if self.turn_from.0 < 0.0 {
            self.turn_from = (x, y);
        }
        if (x - self.turn_from.0).hypot(y - self.turn_from.1) > 3.0 * scale {
            self.pointer_aims = true;
        }
        let moved = (x, y) != self.aimed_from;
        if self.aiming() && self.gesture == Gesture::None && !blocked && inside && moved && self.pointer_aims {
            // The scene of this frame is drawn already: the cue shows where it now points in a frame more.
            self.dirty = true;
            let ball = self.sim.balls[self.struck].p;
            if self.modifiers.shift_key() && self.aimed_from.0 >= 0.0 {
                // The aim turns by as much as the pointer went the way the cue's line sweeps across the screen.
                let center = self.view.position(&self.sim, self.struck);
                let (width, height) = (self.width as f32, self.height as f32);
                let ahead = |aim: V2| self.camera.to_screen(center + vec3(aim.x as f32, 0.0, aim.z as f32) * 0.5, width, height);
                if let (Some(a), Some(b)) = (ahead(self.aim), ahead(rotate(self.aim, 0.01))) {
                    let tangent = b - a;
                    let length = tangent.length();
                    if length > 1e-3 {
                        let along = vec2(x - self.aimed_from.0, y - self.aimed_from.1).dot(tangent * (1.0 / length));
                        self.aim = rotate(self.aim, f64::from(along * 0.0004 / scale)).normalized();
                        self.prediction_dirty = true;
                    }
                }
            } else if let Some(p) = self.pointer_on_plane(radius).filter(|p| (*p - ball).length() > 0.6 * f64::from(radius)) {
                self.aim = (p - ball).normalized();
                self.prediction_dirty = true;
            }
        }
        self.aimed_from = (x, y);

        if !blocked && self.pointer.wheel != 0.0 {
            self.camera.zoom(self.pointer.wheel);
        }
    }

    fn handle_key(&mut self, key: Key) {
        if self.help_visible {
            // Over the help only its own keys work, and full screen.
            match key {
                Key::Escape | Key::F1 => self.help_visible = false,
                Key::F11 => self.toggle_full_screen(),
                _ => {}
            }
            return;
        }
        if self.modifiers.control_key() {
            match key {
                Key::Character('Z') => self.undo(),
                Key::Character('N') => self.new_game(),
                _ => {}
            }
            return;
        }

        let fine = self.modifiers.shift_key();
        let step = if fine { -1 } else { 1 };
        let aiming = self.aiming() && self.gesture == Gesture::None;
        match key {
            Key::Space if aiming => self.shoot_as_aimed(true),
            Key::Up => self.set_power(self.power + if fine { 0.005 } else { 0.025 }),
            Key::Down => self.set_power(self.power - if fine { 0.005 } else { 0.025 }),
            Key::Left if aiming => self.turn_aim(if fine { -0.0004 } else { -0.005 }),
            Key::Right if aiming => self.turn_aim(if fine { 0.0004 } else { 0.005 }),
            Key::Character('W') => self.set_spin(self.side, self.vertical + 0.1),
            Key::Character('S') => self.set_spin(self.side, self.vertical - 0.1),
            Key::Character('A') => self.set_spin(self.side - 0.1, self.vertical),
            Key::Character('D') => self.set_spin(self.side + 0.1, self.vertical),
            Key::Character('X') => self.set_spin(0.0, 0.0),
            Key::Character('C') => self.set_camera(stepped(&CameraMode::ALL, self.camera.mode(), step)),
            Key::Home => {
                self.camera.reset();
                self.follow_aim(false);
            }
            Key::Character('G') => self.set_aim_lines(stepped(&AimLines::ALL, self.aim_lines, step)),
            Key::Character('N') => self.new_game(),
            Key::Character('B') => self.set_game(stepped(&GameType::ALL, self.game_type, step)),
            Key::Character('M') => self.set_mode(stepped(&Mode::ALL, self.mode, step)),
            Key::Character('T') => self.set_theme(self.theme as i32 + step),
            Key::Character('V') => {
                self.sound.enabled = !self.sound.enabled;
                self.save();
            }
            Key::Character('L') => self.toggle_language(),
            Key::Backspace => self.undo(),
            Key::Tab => {
                self.panel_visible = !self.panel_visible;
                self.save();
            }
            Key::F1 => self.help_visible = !self.help_visible,
            Key::F11 => self.toggle_full_screen(),
            Key::Escape => {
                if self.gesture == Gesture::Strike {
                    // The cue drawn back is let go without a stroke.
                    self.gesture = Gesture::None;
                    self.charge = 0.0;
                } else if self.full_screen {
                    self.toggle_full_screen();
                }
            }
            Key::Character(level @ '1'..='5') => self.set_level(level as i32 - '0' as i32),
            _ => {}
        }
    }

    // The interface ----------------------------------------------------------------------------------

    /// Whether a dialog is open over everything else.
    fn modal(&self) -> bool {
        self.help_visible
    }

    /// A text in lines that fit a width, broken at its spaces.
    fn wrap(&self, text: &str, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split(' ') {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && self.painter.measure(FontId::Body, &longer) > width {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            } else {
                line = longer;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// A text cut to fit a width, with an ellipsis where it was cut.
    fn fitted(&self, font: FontId, text: &str, width: f32) -> String {
        if self.painter.measure(font, text) <= width {
            return text.to_owned();
        }
        let mut cut = text.to_owned();
        while cut.chars().nth(1).is_some() && self.painter.measure(font, &format!("{cut}…")) > width {
            cut.pop();
        }
        cut + "…"
    }

    /// The rules of the game on the table, in a few sentences.
    fn rules(&self) -> &'static str {
        self.t(match self.game_type {
            GameType::EightBall => Str::RulesEight,
            GameType::NineBall => Str::RulesNine,
            GameType::Americanka => Str::RulesAmericanka,
        })
    }

    /// Whether the help has no room for its two columns beside the panel: it is then shown in the middle of the
    /// window, in place of the panel.
    fn help_replaces_panel(&self) -> bool {
        self.help_visible && self.free_area().width - 20.0 * self.scale < HELP_WIDTH * self.scale
    }

    fn help_card(&self) -> Rect {
        let scale = self.scale;
        let area = if self.help_replaces_panel() { rect(0.0, 0.0, self.width as f32, self.height as f32) } else { self.free_area() };
        let width = (HELP_WIDTH * scale).min(area.width - 20.0 * scale);
        let rows = (HELP_ROWS + 1 + self.wrap(self.rules(), width - 2.0 * HELP_PAD * scale).len()) as f32;
        let height = (2.0 * HELP_PAD + 44.0 + 12.0 + rows * HELP_ROW) * scale;
        rect(area.x + (area.width - width) / 2.0, (10.0 * scale).max((self.height as f32 - height) / 2.0), width, height)
    }

    fn banner_card(&self) -> Rect {
        let scale = self.scale;
        let title = self.painter.measure(FontId::Display, &self.banner_title) + 80.0 * scale;
        let detail = self.painter.measure(FontId::Body, &self.banner_detail) + 60.0 * scale;
        let width = title.max(detail).max(320.0 * scale);
        let free = self.free_area();
        rect(free.x + (free.width - width) / 2.0, 26.0 * scale - (1.0 - self.banner_fade) * 20.0 * scale, width, 92.0 * scale)
    }

    fn frosted_panels(&self) -> Vec<FrostedPanel> {
        let mut panels = Vec::new();
        if self.panel_slide > 0.001 && !self.help_replaces_panel() {
            panels.push(self.frosted(self.panel_rect(), 18.0, 1.0));
        }
        if self.banner_fade > 0.001 {
            panels.push(self.frosted(self.banner_card(), 18.0, self.banner_fade));
        }
        if self.help_visible {
            panels.push(self.frosted(self.help_card(), 20.0, 1.0));
        }
        panels
    }

    /// Shows a card of news over the table for some seconds, or with none given until the game goes on.
    fn show_banner(&mut self, title: String, detail: String, seconds: f32) {
        self.banner_title = title;
        self.banner_detail = detail;
        self.banner_time = seconds;
    }

    fn name(&self, player: usize) -> String {
        match self.mode {
            Mode::VsComputer => self.t(if player == 0 { Str::NameYou } else { Str::NameComputer }).to_owned(),
            Mode::TwoPlayers => fill(self.t(Str::NamePlayer), &[&(player + 1)]),
            Mode::Demo => fill(self.t(Str::NameComputerN), &[&(player + 1)]),
            Mode::Practice => self.t(Str::NameYou).to_owned(),
        }
    }

    fn winner_title(&self) -> String {
        let winner = self.game.winner.unwrap_or(0);
        if self.game.practice {
            return self.t(Str::TableCleared).to_owned();
        }
        match self.mode {
            Mode::VsComputer => self.t(if winner == 0 { Str::WinYou } else { Str::WinComputer }).to_owned(),
            Mode::TwoPlayers => fill(self.t(Str::WinPlayer), &[&(winner + 1)]),
            Mode::Demo | Mode::Practice => fill(self.t(Str::WinComputerN), &[&(winner + 1)]),
        }
    }

    fn status_title(&self) -> String {
        if self.stage == Stage::Over {
            return self.winner_title();
        }
        let player = self.game.to_play;
        match self.mode {
            Mode::VsComputer => self.t(if player == 0 { Str::ShotYou } else { Str::ShotComputer }).to_owned(),
            Mode::TwoPlayers => fill(self.t(Str::ShotPlayer), &[&(player + 1)]),
            Mode::Demo => fill(self.t(Str::ShotComputerN), &[&(player + 1)]),
            Mode::Practice => self.t(Str::Practice).to_owned(),
        }
    }

    /// What the player to shoot is to do, or what is going on.
    fn status_detail(&self) -> String {
        let game = &self.game;
        let told = match self.stage {
            Stage::Over if self.mode == Mode::Demo => return String::new(),
            Stage::Over => Str::PressNew,
            Stage::Thinking => Str::Thinking,
            Stage::Presenting | Stage::Stroke if !self.human_to_shoot() => Str::Aiming,
            Stage::Rolling => Str::Rolling,
            _ if game.break_shot => Str::Breaking,
            _ if game.in_hand == InHand::Anywhere => Str::BallInHand,
            _ if game.in_hand == InHand::Kitchen => Str::BallInKitchen,
            _ => match (self.game_type, game.groups[game.to_play]) {
                (GameType::EightBall, _) if self.on_eight() => match self.called {
                    Some(pocket) => return fill(self.t(Str::OnEight), &[&self.t(Str::pocket(pocket))]),
                    None => Str::CallPocket,
                },
                (GameType::EightBall, Group::Open) => Str::OpenTable,
                (GameType::EightBall, group) => {
                    let left = fill(self.t(Str::Left), &[&game.balls_left(&self.sim, group)]);
                    return format!("{}  ·  {left}", self.t(if group == Group::Solids { Str::Solids } else { Str::Stripes }));
                }
                (GameType::NineBall, _) => return fill(self.t(Str::HitLowest), &[&game.lowest(&self.sim).unwrap_or(9)]),
                (GameType::Americanka, _) => Str::AnyBall,
            },
        };
        self.t(told).to_owned()
    }

    fn ball_name(&self, ball: usize) -> String {
        if ball == 0 { self.t(Str::CueBall).to_owned() } else { ball.to_string() }
    }

    fn draw_interface(&mut self) {
        if !self.help_replaces_panel() {
            self.draw_panel();
        }
        self.draw_banner();
        self.draw_toasts();
        if self.help_visible {
            self.draw_help();
        }
    }

    /// A ball as a small disc in its colors: stripes with a band, the numbered ones with a white spot.
    fn draw_ball_icon(&mut self, x: f32, y: f32, radius: f32, ball: usize) {
        let russian = self.table.kind == TableKind::Pyramid;
        let color = ball_color(ball, russian);
        let painter = &mut self.painter;
        painter.disc(x, y + radius * 0.12, radius * 1.08, rgba(0, 0, 0, 70));
        if !russian && ball >= 9 {
            painter.disc(x, y, radius, rgb(240, 238, 230));
            painter.fill(rect(x - radius * 0.92, y - radius * 0.5, radius * 1.84, radius), radius * 0.45, color);
        } else {
            painter.disc(x, y, radius, color);
        }
        if ball > 0 && russian {
            painter.disc(x, y, radius * 0.22, rgb(150, 40, 30));
        } else if ball > 0 {
            painter.disc(x, y, radius * 0.38, rgb(245, 244, 238));
        }
        painter.disc(x - radius * 0.35, y - radius * 0.4, radius * 0.22, rgba(255, 255, 255, 90));
    }

    fn draw_status(&mut self, area: Rect) {
        let scale = self.scale;
        let accent = self.accent();
        let middle = area.y + area.height / 2.0;
        let (over, thinking) = (self.stage == Stage::Over, self.stage == Stage::Thinking);
        self.painter.fill(area, 12.0 * scale, rgba(255, 255, 255, 14));

        // The ball the player is on.
        let icon = match (self.game_type, self.game.groups[self.game.to_play]) {
            (GameType::NineBall, _) => self.game.lowest(&self.sim).unwrap_or(0),
            (GameType::EightBall, _) if over || self.on_eight() => 8,
            (GameType::EightBall, Group::Solids) => 1,
            (GameType::EightBall, Group::Stripes) => 9,
            (GameType::EightBall, Group::Open) => 0,
            (GameType::Americanka, _) => self.struck,
        };
        self.draw_ball_icon(area.x + 24.0 * scale, middle, 11.0 * scale, icon);

        let text_x = area.x + 46.0 * scale;
        let line_height = self.painter.line_height(FontId::Heading);
        self.painter.text(FontId::Heading, text_x, middle - line_height + 3.0 * scale, &self.status_title(), if over { accent } else { TEXT_COLOR });
        let room = area.right() - text_x - if thinking { 34.0 } else { 8.0 } * scale;
        let detail = self.fitted(FontId::Body, &self.status_detail(), room);
        self.painter.text(FontId::Body, text_x, middle + 2.0 * scale, &detail, MUTED_COLOR);
        if thinking {
            self.painter.spinner(area.right() - 22.0 * scale, middle, 8.0 * scale, 2.2 * scale, self.time * 5.0, accent);
        }
    }

    /// Whether the balls still on the table are shown in a row under the players.
    fn balls_row(&self) -> bool {
        self.game_type == GameType::NineBall || self.game.practice
    }

    /// The players: who is to shoot, their group or score, and the balls they have left.
    fn draw_players(&mut self, area: Rect) {
        let scale = self.scale;
        let accent = self.accent();
        let row_height = 30.0 * scale;
        let (radius, step) = (6.5 * scale, 15.5 * scale); // of the balls' icons
        let players = if self.game.practice { 1 } else { 2 };
        let body_height = self.painter.line_height(FontId::Body);
        for player in 0..players {
            let y = area.y + player as f32 * row_height;
            let winner = self.game.winner == Some(player);
            let lit = winner || (!self.game.over() && self.game.to_play == player);
            if lit {
                let row = rect(area.x - 6.0 * scale, y + 2.0 * scale, area.width + 12.0 * scale, row_height - 4.0 * scale);
                self.painter.fill(row, 8.0 * scale, accent.fade(if winner { 0.3 } else { 0.16 }));
            }
            self.painter.disc(area.x + 5.0 * scale, y + row_height / 2.0, 3.5 * scale, if lit { accent } else { rgba(255, 255, 255, 40) });
            let mut name = self.name(player);
            if !self.is_human(player) {
                name += &format!("  ·  {}", self.t(Str::level(self.level)));
            }
            let text_y = y + (row_height - body_height) / 2.0;
            self.painter.text(FontId::Body, area.x + 16.0 * scale, text_y, &name, if lit { TEXT_COLOR } else { TEXT_COLOR.fade(0.75) });

            // On the right: the strokes taken, the score, or the balls of the group.
            let right = area.right();
            if self.game.practice {
                let shots = fill(self.t(Str::Shots), &[&self.shots]);
                self.painter.text(FontId::Body, right - self.painter.measure(FontId::Body, &shots), text_y, &shots, MUTED_COLOR);
            } else if self.game_type == GameType::Americanka {
                let of = fill(self.t(Str::ToWin), &[&Match::TARGET]);
                let score = self.game.score(player).to_string();
                let of_x = right - self.painter.measure(FontId::Body, &of);
                self.painter.text(FontId::Body, of_x, text_y, &of, MUTED_COLOR);
                let score_x = of_x - 6.0 * scale - self.painter.measure(FontId::Heading, &score);
                let score_y = y + (row_height - self.painter.line_height(FontId::Heading)) / 2.0;
                self.painter.text(FontId::Heading, score_x, score_y, &score, TEXT_COLOR);
            } else if self.game_type == GameType::EightBall {
                let group = self.game.groups[player];
                if group == Group::Open {
                    let open = self.t(Str::OpenTable);
                    self.painter.text(FontId::Body, right - self.painter.measure(FontId::Body, open), text_y, open, MUTED_COLOR);
                } else {
                    // The balls the player has left, or the eight after them.
                    let mut balls: Vec<usize> = (1..self.sim.count).filter(|ball| group.holds(*ball) && self.sim.balls[*ball].on_table).collect();
                    if balls.is_empty() {
                        balls.push(8);
                    }
                    for (place, ball) in balls.into_iter().rev().enumerate() {
                        self.draw_ball_icon(right - radius - place as f32 * step, y + row_height / 2.0, radius, ball);
                    }
                }
            }
        }

        // Below: the balls still on the table, the one to hit first ringed.
        if self.balls_row() {
            let y = area.y + players as f32 * row_height + 13.0 * scale;
            let lowest = self.game.lowest(&self.sim).filter(|_| self.game_type == GameType::NineBall);
            let mut x = area.x + radius + 2.0 * scale;
            let on_table: Vec<usize> = (1..self.sim.count).filter(|ball| self.sim.balls[*ball].on_table).collect();
            for &ball in &on_table {
                if x >= area.right() {
                    break;
                }
                if lowest == Some(ball) {
                    self.painter.disc(x, y, radius + 2.5 * scale, accent.fade(0.8));
                }
                self.draw_ball_icon(x, y, radius, ball);
                x += step;
            }
            // On the Russian table, with nothing else left, the last ball.
            if on_table.is_empty() && self.table.kind == TableKind::Pyramid {
                self.draw_ball_icon(x, y, radius, 0);
            }
        }
    }

    /// A part of the panel that is dragged over, with the pointer on it or not: whether the pointer, pressed on
    /// it, is still held down.
    fn dragged(&mut self, id: i32, hover: bool) -> bool {
        if hover {
            self.cursor_hand = true;
        }
        if hover && self.pointer.left_pressed {
            self.active_widget = id;
            self.pointer.consumed = true;
        }
        if self.active_widget != id {
            return false;
        }
        if self.pointer.left_released {
            self.active_widget = 0;
            self.pointer.consumed = true;
        }
        self.pointer.left_down
    }

    /// The power of the stroke and where the cue strikes the ball, both set by dragging.
    fn draw_stroke(&mut self, area: Rect) {
        let scale = self.scale;
        let accent = self.accent();
        let (x, y) = (self.pointer.x, self.pointer.y);
        let free = !self.modal() && self.gesture == Gesture::None;
        self.painter.fill(area, 12.0 * scale, rgba(255, 255, 255, 10));
        let inner = area.inset(10.0 * scale);

        // The spin: the ball's face seen from behind, a red dot where the cue meets it.
        let r = inner.height / 2.0;
        let (cx, cy) = (inner.right() - r, inner.y + r);
        let face = match (self.table.kind, self.struck) {
            (TableKind::Pool, _) => rgb(236, 234, 226),
            (TableKind::Pyramid, 0) => rgb(226, 172, 86),
            (TableKind::Pyramid, _) => rgb(232, 224, 200),
        };
        let limit = MAX_SPIN * r;
        let (dot_x, dot_y) = (cx + self.side * r, cy - self.vertical * r);
        let painter = &mut self.painter;
        painter.disc(cx, cy + 1.5 * scale, r + 1.5 * scale, rgba(0, 0, 0, 80));
        painter.disc(cx, cy, r, face.mix(rgb(0, 0, 0), 0.22));
        painter.disc(cx - r * 0.06, cy - r * 0.08, r * 0.9, face);
        painter.disc(cx - r * 0.32, cy - r * 0.38, r * 0.22, rgba(255, 255, 255, 120));
        painter.outline(rect(cx - limit, cy - limit, 2.0 * limit, 2.0 * limit), limit, rgba(0, 0, 0, 50));
        painter.fill(rect(cx - r * 0.8, cy - 0.5 * scale, r * 1.6, scale), 0.0, rgba(0, 0, 0, 36));
        painter.fill(rect(cx - 0.5 * scale, cy - r * 0.8, scale, r * 1.6), 0.0, rgba(0, 0, 0, 36));
        painter.disc(dot_x, dot_y, r * 0.16 + scale, rgba(255, 255, 255, 160));
        painter.disc(dot_x, dot_y, r * 0.16, rgb(210, 34, 30));
        if self.dragged(SPIN_BALL, free && (x - cx).hypot(y - cy) < r) {
            self.set_spin((x - cx) / r, -(y - cy) / r);
        }

        // The power: a bar, with its value in hundredths and as the speed of the ball.
        let (left, right) = (inner.x, cx - r - 16.0 * scale);
        let striking = self.gesture == Gesture::Strike;
        let power = if striking { self.charge } else { self.power };
        let percent = format!("{}%", (power * 100.0).round() as i32);
        let unit = if self.language == Language::Russian { "м/с" } else { "m/s" };
        let speed = format!("{:.1} {unit}", self.speed_for(power));
        let spin = self.t(Str::Spin);
        let (top, low) = (inner.y + scale, inner.bottom() - self.painter.line_height(FontId::Body));
        let bar = rect(left, inner.y + inner.height / 2.0 - 4.0 * scale, right - left, 10.0 * scale);
        let filled = if striking { accent.mix(rgb(255, 255, 255), 0.25) } else { accent.fade(0.85) };
        let label = self.t(Str::Power);
        let painter = &mut self.painter;
        painter.text(FontId::Body, left, top, label, MUTED_COLOR);
        painter.text(FontId::Body, right - painter.measure(FontId::Body, &percent), top, &percent, TEXT_COLOR);
        painter.fill(bar, 5.0 * scale, rgba(255, 255, 255, 20));
        painter.fill(rect(bar.x, bar.y, bar.height.max(bar.width * power), bar.height), 5.0 * scale, filled);
        for tick in 1..4 {
            let tick_x = bar.x + bar.width * tick as f32 / 4.0 - 0.5 * scale;
            painter.fill(rect(tick_x, bar.y + 2.0 * scale, scale, bar.height - 4.0 * scale), 0.0, rgba(0, 0, 0, 50));
        }
        painter.text(FontId::Body, left, low, &speed, MUTED_COLOR.fade(0.85));
        painter.text(FontId::Body, right - painter.measure(FontId::Body, spin), low, spin, MUTED_COLOR.fade(0.85));
        let reach = rect(bar.x - 4.0 * scale, bar.y - 8.0 * scale, bar.width + 8.0 * scale, bar.height + 16.0 * scale);
        if self.dragged(POWER_BAR, free && reach.contains(x, y)) {
            self.set_power((x - bar.x) / bar.width);
        }
    }

    fn draw_history(&mut self, area: Rect) {
        let scale = self.scale;
        self.painter.fill(area, 12.0 * scale, rgba(0, 0, 0, 40));
        if self.history.is_empty() {
            self.painter.text_centered(FontId::Body, area, self.t(Str::NoShotsYet), MUTED_COLOR);
            return;
        }

        // The last strokes in lines that fit: each with its kind, and whether it begins its entry.
        let inner = area.inset(9.0 * scale);
        let mut lines = Vec::new();
        for entry in &self.history[self.history.len().saturating_sub(80)..] {
            let wrapped = self.wrap(&entry.text, inner.width - 14.0 * scale);
            lines.extend(wrapped.into_iter().enumerate().map(|(index, line)| (line, entry.kind, index == 0)));
        }
        let row_height = (22.0 * scale).round();
        let visible = ((inner.height / row_height) as usize).max(1);
        let max_scroll = lines.len().saturating_sub(visible) as f32;
        if area.contains(self.pointer.x, self.pointer.y) && self.pointer.wheel != 0.0 && !self.help_visible {
            self.history_scroll = (self.history_scroll - self.pointer.wheel * 3.0).clamp(0.0, max_scroll);
            self.follow_history = self.history_scroll >= max_scroll;
            self.pointer.wheel = 0.0;
        }
        if self.follow_history {
            self.history_scroll = max_scroll;
        }
        self.history_scroll = self.history_scroll.clamp(0.0, max_scroll);

        let accent = self.accent();
        let first = self.history_scroll as usize;
        let body_height = self.painter.line_height(FontId::Body);
        for (row, (index, (text, kind, begins))) in lines.iter().enumerate().skip(first).take(visible).enumerate() {
            let y = inner.y + row as f32 * row_height;
            let color = match kind {
                HistoryKind::Stroke => TEXT_COLOR,
                HistoryKind::Foul => FOUL_COLOR,
                HistoryKind::End => accent,
            };
            if *begins {
                self.painter.disc(inner.x + 3.0 * scale, y + row_height / 2.0, 2.5 * scale, color.fade(0.7));
            }
            // The strokes before the last are a little dimmer.
            let bright = index + 1 == lines.len() || *kind != HistoryKind::Stroke;
            self.painter.text(FontId::Body, inner.x + 14.0 * scale, y + (row_height - body_height) / 2.0, text, if bright { color } else { color.fade(0.82) });
        }
        if max_scroll > 0.0 {
            let bar_height = inner.height * visible as f32 / lines.len() as f32;
            let bar_y = inner.y + (inner.height - bar_height) * (self.history_scroll / max_scroll);
            self.painter.fill(rect(area.right() - 5.0 * scale, bar_y, 3.0 * scale, bar_height), 1.5 * scale, rgba(255, 255, 255, 50));
        }
    }

    fn draw_panel(&mut self) {
        if self.panel_slide <= 0.001 {
            return;
        }
        let scale = self.scale;
        let panel = self.panel_rect();
        if panel.contains(self.pointer.x, self.pointer.y) && (self.pointer.left_pressed || self.pointer.right_pressed) && self.gesture == Gesture::None {
            self.pointer.consumed = true;
        }
        self.painter.shadow(panel, 22.0 * scale, rgba(0, 0, 0, 70));
        self.painter.fill(panel, 18.0 * scale, rgba(16, 18, 26, 120));
        self.painter.outline(panel, 18.0 * scale, rgba(255, 255, 255, 24));

        // In a low window everything is packed closer, and the footer goes.
        let compact = panel.height < 820.0 * scale;
        let sized = |packed: f32, roomy: f32| if compact { packed * scale } else { roomy * scale };
        let pad = sized(16.0, 20.0);
        let (x, width) = (panel.x + pad, panel.width - 2.0 * pad);
        let mut y = panel.y + pad;

        self.painter.text(FontId::Heading, x, y, self.t(Str::Title), TEXT_COLOR);
        if self.button(HELP_BUTTON, rect(panel.right() - pad - 30.0 * scale, y - 2.0 * scale, 30.0 * scale, 30.0 * scale), "?", true, false) {
            self.help_visible = !self.help_visible;
        }
        y += sized(38.0, 44.0);

        let status_height = sized(54.0, 62.0);
        self.draw_status(rect(x, y, width, status_height));
        y += status_height + sized(8.0, 12.0);

        let players = if self.game.practice { 1.0 } else { 2.0 };
        let players_height = (players * 30.0 + if self.balls_row() { 28.0 } else { 0.0 }) * scale;
        self.draw_players(rect(x + 4.0 * scale, y, width - 8.0 * scale, players_height));
        y += players_height + sized(8.0, 12.0);

        let stroke_height = sized(72.0, 80.0);
        self.draw_stroke(rect(x, y, width, stroke_height));
        y += stroke_height + sized(10.0, 14.0);

        // From the bottom up: the footer, the switches, the settings and the buttons; the shots take the space
        // between.
        let mut bottom = panel.bottom() - pad;
        if !compact {
            let footer_height = self.painter.line_height(FontId::Body);
            self.painter.text_centered(FontId::Body, rect(x, bottom - footer_height, width, footer_height), self.t(Str::Footer), MUTED_COLOR.fade(0.8));
            bottom -= footer_height + 14.0 * scale;
        }

        let (row_height, gap) = (sized(29.0, 34.0), sized(5.0, 8.0));
        let half = (width - gap) / 2.0;
        bottom -= row_height;
        if self.button(SOUND_BUTTON, rect(x, bottom, half, row_height), self.t(Str::Sound), true, self.sound.enabled) {
            self.sound.enabled = !self.sound.enabled;
            self.save();
        }
        if self.button(LANGUAGE_BUTTON, rect(x + half + gap, bottom, half, row_height), self.t(Str::LanguageName), true, false) {
            self.toggle_language();
        }
        bottom -= gap;

        let theme = self.theme();
        let choices = [
            (THEME_SELECTOR, Str::Theme, (if self.language == Language::Russian { theme.name_russian } else { theme.name_english }).to_owned()),
            (AIM_SELECTOR, Str::Aim, self.t(self.aim_lines.name()).to_owned()),
            (LEVEL_SELECTOR, Str::Level, format!("{} · {}", self.level, self.t(Str::level(self.level)))),
            (MODE_SELECTOR, Str::Mode, self.t(self.mode.name()).to_owned()),
            (GAME_SELECTOR, Str::Game, self.t(game_name(self.game_type)).to_owned()),
        ];
        for (id, label, value) in choices {
            bottom -= row_height;
            let change = self.selector(id, rect(x, bottom, width, row_height), self.t(label), &value);
            if change != 0 {
                match id {
                    THEME_SELECTOR => self.set_theme(self.theme as i32 + change),
                    AIM_SELECTOR => self.set_aim_lines(stepped(&AimLines::ALL, self.aim_lines, change)),
                    LEVEL_SELECTOR => self.set_level(self.level + change),
                    MODE_SELECTOR => self.set_mode(stepped(&Mode::ALL, self.mode, change)),
                    _ => self.set_game(stepped(&GameType::ALL, self.game_type, change)),
                }
            }
            bottom -= sized(3.0, 6.0);
        }
        bottom -= sized(4.0, 8.0);

        let button_height = sized(31.0, 38.0);
        bottom -= button_height;
        let view = format!("{}: {}", self.t(Str::Camera), self.t(camera_name(self.camera.mode())));
        if self.button(CAMERA_BUTTON, rect(x, bottom, width, button_height), &view, true, false) {
            self.set_camera(stepped(&CameraMode::ALL, self.camera.mode(), 1));
        }
        bottom -= gap + button_height;
        if self.button(NEW_GAME_BUTTON, rect(x, bottom, half, button_height), self.t(Str::NewGame), true, self.stage == Stage::Over) {
            self.new_game();
        }
        let can_undo = !self.undo.is_empty() && self.mode != Mode::Demo;
        if self.button(UNDO_BUTTON, rect(x + half + gap, bottom, half, button_height), self.t(Str::UndoShot), can_undo, false) {
            self.undo();
        }
        bottom -= sized(10.0, 14.0);

        // The shots so far, where there is room for them.
        let label_height = self.painter.line_height(FontId::Body) + 6.0 * scale;
        if bottom - y - label_height > 36.0 * scale {
            self.painter.text(FontId::Body, x, y, self.t(Str::History), MUTED_COLOR);
            self.draw_history(rect(x, y + label_height, width, bottom - y - label_height));
        }
    }

    fn draw_banner(&mut self) {
        if self.banner_fade <= 0.001 {
            return;
        }
        let scale = self.scale;
        let fade = self.banner_fade;
        let card = self.banner_card();
        self.painter.shadow(card, 24.0 * scale, rgba(0, 0, 0, 120).fade(fade));
        self.painter.fill(card, 18.0 * scale, rgba(14, 16, 24, 150).fade(fade));
        self.painter.outline(card, 18.0 * scale, self.accent().fade(0.6 * fade));
        self.painter.text_centered(FontId::Display, rect(card.x, card.y + 8.0 * scale, card.width, 48.0 * scale), &self.banner_title, TEXT_COLOR.fade(fade));
        self.painter.text_centered(FontId::Body, rect(card.x, card.y + 54.0 * scale, card.width, 26.0 * scale), &self.banner_detail, MUTED_COLOR.fade(fade));
    }

    fn draw_help(&mut self) {
        let scale = self.scale;
        self.painter.fill(rect(0.0, 0.0, self.width as f32, self.height as f32), 0.0, rgba(0, 0, 0, 110));

        let (row_height, pad) = (HELP_ROW * scale, HELP_PAD * scale);
        let card = self.help_card();
        let accent = self.accent();
        self.painter.shadow(card, 26.0 * scale, rgba(0, 0, 0, 140));
        self.painter.fill(card, 20.0 * scale, rgba(18, 20, 28, 175));
        self.painter.outline(card, 20.0 * scale, rgba(255, 255, 255, 30));
        self.painter.text(FontId::Heading, card.x + pad, card.y + pad - 4.0 * scale, self.t(Str::Controls), TEXT_COLOR);
        let top = card.y + pad + 44.0 * scale;
        // The first column, one line shorter, takes a little over half the card.
        let first_rows = HELP_ROWS - 1;
        let left_width = (card.width - 2.0 * pad) * 0.52;
        for (index, (named, keys, action)) in HELP_LINES.into_iter().enumerate() {
            let (column_x, keys_width, row) =
                if index < first_rows { (card.x + pad, 172.0 * scale, index) } else { (card.x + pad + left_width, 150.0 * scale, index - first_rows) };
            let y = top + row as f32 * row_height;
            self.painter.text(FontId::Body, column_x, y, named.map_or(keys, |id| self.t(id)), accent);
            self.painter.text(FontId::Body, column_x + keys_width, y, self.t(action), TEXT_COLOR);
        }
        let mut y = top + HELP_ROWS as f32 * row_height + 12.0 * scale;
        self.painter.text(FontId::Body, card.x + pad, y, self.t(Str::Rules), accent);
        for line in self.wrap(self.rules(), card.width - 2.0 * pad) {
            y += row_height;
            self.painter.text(FontId::Body, card.x + pad, y, &line, MUTED_COLOR);
        }

        let close = self.button(HELP_CLOSE, rect(card.right() - pad - 30.0 * scale, card.y + pad - 8.0 * scale, 30.0 * scale, 30.0 * scale), "×", true, false);
        if close || (self.pointer.left_pressed && !card.contains(self.pointer.x, self.pointer.y)) {
            self.help_visible = false;
        }
        if self.pointer.left_pressed || self.pointer.right_pressed {
            self.pointer.consumed = true;
        }
    }
}
