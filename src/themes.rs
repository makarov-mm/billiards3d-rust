//! The looks of the room and the table: the cloth, the wood, the pockets, the floor, and the lamp over the table.

use std::sync::LazyLock;

use crate::math::{Vec2, Vec3, vec2, vec3};

/// A lit panel of the studio, seen in the reflections.
#[derive(Clone)]
pub struct StudioPanel {
    pub direction: Vec3, // toward the panel
    pub roll: f32,
    pub half_size: Vec2, // as tangents of the angles
    pub corner: f32,
    pub softness: f32,
    pub radiance: Vec3,
    pub falloff: f32,
}

/// A panel that stands upright and fades evenly towards its edges.
fn panel(direction: Vec3, half_size: Vec2, corner: f32, softness: f32, radiance: Vec3) -> StudioPanel {
    StudioPanel { direction, roll: 0.0, half_size, corner, softness, radiance, falloff: 0.3 }
}

/// The lamp over the table, and a dim room round it.
fn lamp(radiance: Vec3, fill: Vec3) -> Vec<StudioPanel> {
    vec![
        panel(vec3(0.0, 1.0, 0.0), vec2(0.75, 0.32), 0.05, 0.08, radiance),
        panel(vec3(0.0, 1.0, 0.0), vec2(1.4, 0.8), 0.3, 0.6, radiance * 0.08),
        panel(vec3(0.9, 0.25, 0.35), vec2(0.8, 0.3), 0.1, 0.3, fill),
        panel(vec3(-0.9, 0.25, -0.35), vec2(0.8, 0.3), 0.1, 0.3, fill * 0.7),
        panel(vec3(0.1, 0.3, 0.95), vec2(1.2, 0.25), 0.1, 0.4, fill * 0.5),
    ]
}

#[derive(Clone)]
pub struct Theme {
    pub name_english: &'static str,
    pub name_russian: &'static str,

    pub cloth: Vec3,
    pub cloth_roughness: f32,
    pub cloth_nap: f32,
    pub cloth_sheen: f32,
    pub cloth_wear: f32,
    pub rail: Vec3,
    pub rail_roughness: f32,
    pub rail_clearcoat: f32,
    pub rail_pattern: f32, // 0 wood, 1 lacquer
    pub rail_seed: f32,
    pub frame: Vec3,
    pub frame_roughness: f32,
    pub frame_clearcoat: f32,
    pub frame_pattern: f32,
    pub frame_seed: f32,
    pub pocket: Vec3,
    pub pocket_roughness: f32,
    pub floor: Vec3,
    pub floor_roughness: f32,
    pub floor_pattern: f32, // 0 boards, 1 carpet, 2 stone
    pub sight: Vec3,
    pub sight_metallic: f32,
    pub sight_roughness: f32,
    pub sight_shape: f32, // 0 diamonds, 1 dots
    pub sight_glow: f32,
    pub ball_roughness: f32,
    pub ball_coat_roughness: f32,

    // The light.
    pub key_direction: Vec3,
    pub key_radiance: Vec3,
    pub key_softness: f32, // tangent of the light's angular radius
    pub ceiling: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
    pub panels: Vec<StudioPanel>, // eight at most
    pub diffuse_light: f32,
    pub reflected_light: f32,
    pub background: f32,
    pub fog: Vec3,
    pub exposure: f32,
    pub bloom: f32,
    pub vignette: f32,

    pub accent: Vec3, // highlights, the aim and the interface
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            name_english: "",
            name_russian: "",
            cloth: Vec3::ZERO,
            cloth_roughness: 0.9,
            cloth_nap: 1.0,
            cloth_sheen: 0.3,
            cloth_wear: 1.0,
            rail: Vec3::ZERO,
            rail_roughness: 0.3,
            rail_clearcoat: 0.8,
            rail_pattern: 0.0,
            rail_seed: 0.3,
            frame: Vec3::ZERO,
            frame_roughness: 0.35,
            frame_clearcoat: 0.6,
            frame_pattern: 0.0,
            frame_seed: 0.6,
            pocket: Vec3::ZERO,
            pocket_roughness: 0.6,
            floor: Vec3::ZERO,
            floor_roughness: 0.5,
            floor_pattern: 0.0,
            sight: Vec3::ZERO,
            sight_metallic: 0.0,
            sight_roughness: 0.2,
            sight_shape: 0.0,
            sight_glow: 0.0,
            ball_roughness: 0.06,
            ball_coat_roughness: 0.02,
            key_direction: Vec3::Y,
            key_radiance: Vec3::ZERO,
            key_softness: 0.15,
            ceiling: Vec3::ZERO,
            horizon: Vec3::ZERO,
            ground: Vec3::ZERO,
            panels: Vec::new(),
            diffuse_light: 1.0,
            reflected_light: 1.0,
            background: 0.5,
            fog: Vec3::ZERO,
            exposure: 1.0,
            bloom: 0.04,
            vignette: 0.45,
            accent: Vec3::ZERO,
        }
    }
}

pub const THEME_COUNT: usize = 4;

pub fn themes() -> &'static [Theme; THEME_COUNT] {
    static THEMES: LazyLock<[Theme; THEME_COUNT]> = LazyLock::new(|| [classic(), tournament(), club(), night()]);
    &THEMES
}

/// Green cloth, mahogany, pearl sights, a wooden floor.
fn classic() -> Theme {
    Theme {
        name_english: "Classic",
        name_russian: "Классика",
        cloth: vec3(0.016, 0.125, 0.044),
        rail: vec3(0.2, 0.05, 0.022),
        rail_seed: 0.37,
        frame: vec3(0.12, 0.03, 0.014),
        pocket: vec3(0.025, 0.018, 0.014),
        floor: vec3(0.12, 0.07, 0.04),
        floor_roughness: 0.45,
        sight: vec3(0.85, 0.83, 0.78),
        sight_roughness: 0.15,
        key_direction: vec3(0.1, 1.0, 0.22),
        key_radiance: vec3(5.0, 4.75, 4.3),
        ceiling: vec3(0.01, 0.01, 0.01),
        horizon: vec3(0.03, 0.024, 0.018),
        ground: vec3(0.012, 0.01, 0.008),
        panels: lamp(vec3(9.0, 8.4, 7.4), vec3(0.12, 0.1, 0.08)),
        diffuse_light: 0.8,
        background: 0.4,
        fog: vec3(0.012, 0.01, 0.008),
        exposure: 0.95,
        accent: vec3(0.35, 0.78, 1.0),
        ..Theme::default()
    }
}

/// Blue cloth, black lacquer and chrome, a grey carpet: a tournament hall.
fn tournament() -> Theme {
    Theme {
        name_english: "Tournament",
        name_russian: "Турнир",
        cloth: vec3(0.012, 0.065, 0.23),
        cloth_roughness: 0.85,
        rail: vec3(0.012, 0.012, 0.014),
        rail_roughness: 0.15,
        rail_clearcoat: 1.0,
        rail_pattern: 1.0,
        frame: vec3(0.01, 0.01, 0.012),
        frame_roughness: 0.2,
        frame_pattern: 1.0,
        pocket: vec3(0.012, 0.012, 0.014),
        floor: vec3(0.03, 0.032, 0.036),
        floor_roughness: 0.95,
        floor_pattern: 1.0,
        sight: vec3(0.8, 0.82, 0.85),
        sight_metallic: 1.0,
        sight_roughness: 0.12,
        key_direction: vec3(0.08, 1.0, 0.18),
        key_radiance: vec3(5.2, 5.2, 5.3),
        key_softness: 0.2,
        ceiling: vec3(0.012, 0.013, 0.016),
        horizon: vec3(0.03, 0.032, 0.04),
        ground: vec3(0.01, 0.01, 0.012),
        panels: lamp(vec3(9.5, 9.5, 9.7), vec3(0.1, 0.11, 0.14)),
        diffuse_light: 0.9,
        background: 0.4,
        fog: vec3(0.01, 0.011, 0.014),
        exposure: 1.0,
        accent: vec3(0.4, 0.8, 1.0),
        ..Theme::default()
    }
}

/// Wine-red cloth, walnut, brass dots, a stone floor: a club room.
fn club() -> Theme {
    Theme {
        name_english: "Club",
        name_russian: "Клуб",
        cloth: vec3(0.17, 0.018, 0.026),
        rail: vec3(0.11, 0.055, 0.025),
        rail_seed: 0.71,
        frame: vec3(0.075, 0.036, 0.017),
        frame_seed: 0.2,
        pocket: vec3(0.06, 0.03, 0.015),
        floor: vec3(0.05, 0.045, 0.04),
        floor_roughness: 0.3,
        floor_pattern: 2.0,
        sight: vec3(0.95, 0.7, 0.33),
        sight_metallic: 1.0,
        sight_roughness: 0.25,
        sight_shape: 1.0,
        key_direction: vec3(0.12, 1.0, 0.25),
        key_radiance: vec3(5.0, 4.5, 3.8),
        ceiling: vec3(0.012, 0.009, 0.007),
        horizon: vec3(0.035, 0.025, 0.016),
        ground: vec3(0.012, 0.009, 0.007),
        panels: lamp(vec3(9.0, 8.0, 6.6), vec3(0.14, 0.1, 0.07)),
        diffuse_light: 0.8,
        background: 0.4,
        fog: vec3(0.014, 0.01, 0.007),
        exposure: 1.08,
        accent: vec3(1.0, 0.72, 0.35),
        ..Theme::default()
    }
}

/// Dark teal cloth, glowing sights and a cool, dim room.
fn night() -> Theme {
    let mut panels = lamp(vec3(6.8, 7.4, 8.4), vec3(0.05, 0.08, 0.16));
    panels.push(panel(vec3(-0.3, 0.2, 0.93), vec2(1.0, 0.03), 0.01, 0.02, vec3(1.0, 3.0, 4.0)));
    Theme {
        name_english: "Night",
        name_russian: "Ночь",
        cloth: vec3(0.006, 0.06, 0.07),
        cloth_sheen: 0.5,
        rail: vec3(0.02, 0.02, 0.025),
        rail_roughness: 0.2,
        rail_clearcoat: 1.0,
        rail_pattern: 1.0,
        frame: vec3(0.012, 0.012, 0.016),
        frame_pattern: 1.0,
        pocket: vec3(0.01, 0.01, 0.012),
        floor: vec3(0.012, 0.014, 0.02),
        floor_roughness: 0.9,
        floor_pattern: 1.0,
        sight: vec3(0.2, 0.85, 1.0),
        sight_roughness: 0.3,
        sight_shape: 1.0,
        sight_glow: 2.5,
        key_direction: vec3(0.05, 1.0, 0.15),
        key_radiance: vec3(3.6, 3.9, 4.4),
        key_softness: 0.12,
        ceiling: vec3(0.004, 0.005, 0.01),
        horizon: vec3(0.01, 0.015, 0.03),
        ground: vec3(0.003, 0.004, 0.006),
        panels,
        diffuse_light: 1.0,
        reflected_light: 1.1,
        background: 0.5,
        fog: vec3(0.004, 0.006, 0.012),
        exposure: 1.15,
        bloom: 0.07,
        vignette: 0.55,
        accent: vec3(0.2, 0.85, 1.0),
        ..Theme::default()
    }
}
