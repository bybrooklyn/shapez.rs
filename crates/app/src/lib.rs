//! The shapez.rs game around the simulation and the renderer: input, the
//! camera controls, the building placer, the HUD and the game loop. The
//! window lives in `main.rs`; everything here can be driven by a test script.

pub mod api;
pub mod audio;
pub mod blueprint_placer;
pub mod building_info;
pub mod changelog_data;
pub mod clipboard;
pub mod color_blind;
pub mod constant_signal;
pub mod controls;
pub mod debug_info;
pub mod dialogs;
pub mod game;
pub mod gamepad;
pub mod hud;
pub mod input;
pub mod layer_preview;
pub mod main_menu;
pub mod mass_select;
pub mod miner_highlight;
pub mod pacer;
pub mod placer;
pub mod press;
pub mod puzzle_hud;
pub mod puzzle_menu;
pub mod screenshot;
pub mod settings_menu;
pub mod settings_screen;
pub mod shape_tooltip;
pub mod shape_viewer;
pub mod shell;
pub mod statistics;
pub mod textual;
pub mod tutorial_overlay;
pub mod waypoints;
pub mod window;
pub mod wire_info;
