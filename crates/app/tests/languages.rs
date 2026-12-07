//! Choosing a language: from the settings (the restart dialog's restart)
//! and from the main menu's language button (a restart at once). Runs in
//! its own process because the language is the whole app's.

use std::path::PathBuf;

use shapez_app::input::MouseButton;
use shapez_app::shell::Shell;
use shapez_render::assets::Assets;
use shapez_render::canvas::{log_text, take_text_log};
use shapez_render::draw::Rect;
use shapez_render::translations::LANGUAGES;
use shapez_save::AppSettings;

fn run(shell: &mut Shell, ms: f64) {
    let mut left = ms;
    while left > 0.0 {
        shell.frame(16.0);
        left -= 16.0;
    }
}

fn press_at(shell: &mut Shell, r: Rect) {
    let (x, y) = r.center();
    shell.mouse_move([x, y]);
    shell.mouse_down([x, y], MouseButton::Left);
    shell.mouse_up([x, y], MouseButton::Left);
}

fn index_of(id: &str) -> usize {
    LANGUAGES.iter().position(|l| l.0 == id).unwrap()
}

/// The text the current screen draws.
fn drawn(shell: &mut Shell) -> Vec<String> {
    log_text();
    shell.draw();
    take_text_log()
}

#[test]
fn picking_a_language_restarts_the_app_in_it() {
    let dir = std::env::temp_dir().join(format!("shapez-languages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // A stored language, as auto-detect leaves it.
    let mut settings = AppSettings::default();
    assert!(settings.set("language", shapez_save::SettingValue::Enum("en".into())));
    settings.save(&dir).unwrap();
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    shell.init_language();
    run(&mut shell, 400.0);
    assert!(drawn(&mut shell).iter().any(|s| s == "PLAY"));

    // The settings: the language's chooser, German, then the restart
    // dialog (later, restart).
    let r = shell.menu_rect("settings").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 450.0);
    let r = shell.settings_rect("category:0").unwrap();
    press_at(&mut shell, r);
    let r = shell.settings_rect("value:0").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 300.0);
    let options = drawn(&mut shell);
    for (_, name, ..) in LANGUAGES {
        assert!(options.iter().any(|s| s == name), "{name} offered");
    }
    let r = shell.dialog_rect(index_of("de"), true).unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 300.0);
    assert_eq!(AppSettings::load(&dir).enum_id("language"), "de");
    // Still English until the restart.
    assert!(drawn(&mut shell).iter().any(|s| s == "RESTART"));
    let r = shell.dialog_rect(1, false).unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 600.0);
    assert_eq!(shell.state_name(), "menu");
    assert!(drawn(&mut shell).iter().any(|s| s == "SPIELEN"));

    // The menu's language button: French, and the menu comes back in it.
    let r = shell.menu_rect("language").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 300.0);
    let r = shell.dialog_rect(index_of("fr"), true).unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 600.0);
    assert_eq!(AppSettings::load(&dir).enum_id("language"), "fr");
    assert!(drawn(&mut shell).iter().any(|s| s == "JOUER"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_first_start_shows_the_detected_languages_flag() {
    let dir = std::env::temp_dir().join(format!("shapez-langflag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // No settings yet: the language is "auto-detect" until startup picks one.
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    shell.init_language();
    let stored = AppSettings::load(&dir).enum_id("language").to_string();
    assert_ne!(stored, "auto-detect");
    match &shell.screen {
        shapez_app::shell::Screen::Menu(menu) => assert_eq!(menu.language, stored),
        _ => panic!("the menu"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
