//! Every screen in a pseudo-language (English with each letter accented):
//! any plain ASCII letter drawn was never looked up in the translations,
//! so it would stay English in every language.

use std::collections::BTreeSet;
use std::path::PathBuf;

use shapez_app::game::StateRequest;
use shapez_app::input::{Key, MouseButton};
use shapez_app::shell::{Screen, Shell};
use shapez_render::assets::Assets;
use shapez_render::canvas::{log_text, take_text_log};
use shapez_render::draw::Rect;
use shapez_render::translations;

fn run(shell: &mut Shell, ms: f64) {
    let mut left = ms;
    while left > 0.0 {
        shell.frame(16.0);
        left -= 16.0;
    }
    shell.draw();
}

fn press_at(shell: &mut Shell, r: Rect) {
    let (x, y) = r.center();
    shell.mouse_move([x, y]);
    shell.mouse_down([x, y], MouseButton::Left);
    shell.mouse_up([x, y], MouseButton::Left);
}

fn key(shell: &mut Shell, k: Key) {
    shell.key_down(k);
    shell.key_up(k);
    run(shell, 50.0);
}

/// Text upstream writes in English whatever the language (its markup).
const UPSTREAM_ENGLISH: [&str; 1] = ["No mods are currently installed."];

/// The port's own English text, which the original's translations have no
/// entry for: the menu footer's unofficial-port note.
const PORT_ENGLISH: [&str; 1] = [shapez_app::main_menu::PORT_NOTE];

/// Whether `s` has no English word that should have been translated:
/// single letters and `F1`-style keys, Roman numbers and the build's
/// commit hash are not words.
fn allowed(s: &str) -> bool {
    // Language names are each in their own language.
    if UPSTREAM_ENGLISH.contains(&s)
        || PORT_ENGLISH.contains(&s)
        || translations::LANGUAGES.iter().any(|l| l.1 == s)
    {
        return true;
    }
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.chars().filter(char::is_ascii_alphabetic).count() >= 2)
        .all(|w| {
            let key = w.starts_with('F') && w[1..].chars().all(|c| c.is_ascii_digit());
            let roman = w.chars().all(|c| "IVXLCDM".contains(c));
            let hash = w.len() >= 7
                && w.chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
            key || roman || hash
        })
}

#[test]
fn every_screen_draws_translated_text() {
    translations::set_translations(translations::pseudo_english().unwrap());
    let dir = std::env::temp_dir().join(format!("shapez-pseudo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The language preload leaves stored (auto-detect resolved).
    let mut settings = shapez_save::AppSettings::default();
    assert!(settings.set("language", shapez_save::SettingValue::Enum("en".into())));
    settings.save(&dir).unwrap();
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    log_text();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut collect = |shell: &mut Shell, at: &str| {
        shell.draw();
        for s in take_text_log() {
            seen.push((at.to_string(), s));
        }
    };
    run(&mut shell, 400.0);
    collect(&mut shell, "menu");
    // The settings, each category and a chooser.
    let r = shell.menu_rect("settings").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 450.0);
    for c in 0..4 {
        let r = shell.settings_rect(&format!("category:{c}")).unwrap();
        press_at(&mut shell, r);
        run(&mut shell, 50.0);
        collect(&mut shell, &format!("settings {c}"));
    }
    let r = shell.settings_rect("category:0").unwrap();
    press_at(&mut shell, r);
    let r = shell.settings_rect("value:0").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 300.0);
    collect(&mut shell, "language chooser");
    key(&mut shell, Key::Escape);
    for page in ["keybindings", "about"] {
        if let Some(r) = shell.settings_rect(page) {
            press_at(&mut shell, r);
            run(&mut shell, 450.0);
            collect(&mut shell, page);
            key(&mut shell, Key::Escape);
            run(&mut shell, 450.0);
        }
    }
    key(&mut shell, Key::Escape);
    run(&mut shell, 450.0);
    let r = shell.menu_rect("mods").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 450.0);
    collect(&mut shell, "mods");
    key(&mut shell, Key::Escape);
    run(&mut shell, 450.0);
    // A game: the HUD, the shop, the statistics, the pause menu.
    let r = shell.menu_rect("main").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 600.0);
    collect(&mut shell, "game");
    key(&mut shell, Key::ch('1'));
    shell.mouse_move([600.0, 300.0]);
    run(&mut shell, 100.0);
    collect(&mut shell, "placing");
    key(&mut shell, Key::Escape);
    key(&mut shell, Key::ch('F'));
    run(&mut shell, 400.0);
    collect(&mut shell, "shop");
    key(&mut shell, Key::Escape);
    key(&mut shell, Key::ch('G'));
    run(&mut shell, 400.0);
    collect(&mut shell, "statistics");
    key(&mut shell, Key::Escape);
    run(&mut shell, 400.0);
    key(&mut shell, Key::Escape);
    run(&mut shell, 400.0);
    collect(&mut shell, "pause");
    key(&mut shell, Key::Escape);
    // Back to the menu, now with a savegame.
    if let Screen::Game(g) = &mut shell.screen {
        g.request = Some(StateRequest::Menu);
    }
    run(&mut shell, 800.0);
    collect(&mut shell, "menu with a game");
    let r = shell.menu_rect("delete:0").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 300.0);
    collect(&mut shell, "delete dialog");

    if std::env::var_os("PSEUDO_DUMP").is_some() {
        let all: BTreeSet<String> = seen.iter().map(|(at, s)| format!("{at}: {s}")).collect();
        eprintln!("{}", all.into_iter().collect::<Vec<_>>().join("\n"));
    }
    let bad: BTreeSet<String> = seen
        .iter()
        .filter(|(_, s)| !allowed(s))
        .map(|(at, s)| format!("{at}: {s:?}"))
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        bad.is_empty(),
        "untranslated:\n{}",
        bad.into_iter().collect::<Vec<_>>().join("\n")
    );
}
