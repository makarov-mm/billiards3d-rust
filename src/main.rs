//! 3D Billiards: eight-ball and nine-ball on a pool table, and «Американка» on a Russian one, on OpenGL 4.6.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod camera;
mod gfx;
mod math;
mod physics;
mod platform;
mod prediction;
mod random;
mod renderer;
mod rules;
mod settings;
mod shaders;
mod shot;
mod sound;
mod strings;
mod table_model;
mod table_view;
mod text;
mod themes;
mod ui;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    if let Err(error) = app::run() {
        platform::show_error("3D Billiards", &error.to_string());
        std::process::exit(1);
    }
}
