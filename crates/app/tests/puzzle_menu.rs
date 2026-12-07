//! The puzzle DLC's way in: the main menu's puzzle button, its
//! recommendation, the login's token dialog (cancel, offline, retry, a
//! token) and the puzzle menu (categories, search, create, back). Runs in
//! its own process because the API token and the last category are the
//! whole app's. The server isn't reached: without a token every list
//! fails with `not-logged-in` at once, as upstream's `apiListPuzzles` does.

use std::path::PathBuf;

use shapez_app::api;
use shapez_app::game::StateRequest;
use shapez_app::input::{Key, MouseButton};
use shapez_app::shell::{Screen, Shell};
use shapez_render::assets::Assets;
use shapez_render::canvas::{log_text, take_text_log};
use shapez_render::draw::Rect;
use shapez_render::translations::t;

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

fn press_key(shell: &mut Shell, key: Key) {
    shell.key_down(key);
    shell.key_up(key);
}

/// The text the current screen draws, in lower case.
fn drawn(shell: &mut Shell) -> Vec<String> {
    log_text();
    shell.draw();
    take_text_log().iter().map(|s| s.to_lowercase()).collect()
}

fn shows(shell: &mut Shell, text: &str) -> bool {
    // Dialog text comes a word at a time (and breaks at hyphens).
    let squash = |s: &str| s.split_whitespace().collect::<String>();
    squash(&drawn(shell).concat()).contains(&squash(&text.to_lowercase()))
}

fn dialog_button(shell: &mut Shell, index: usize) {
    let r = shell.dialog_rect(index, false).expect("a dialog button");
    press_at(shell, r);
}

/// The puzzle button, its recommendation's "play anyway", then the
/// login.
fn enter_login(shell: &mut Shell) {
    let r = shell.menu_rect("puzzle").expect("the puzzle button");
    press_at(shell, r);
    assert!(shows(
        shell,
        &t("dialogs.puzzlePlayRegularRecommendation.title")
    ));
    // `ok:bad:timeout` takes the mouse after a second.
    run(shell, 1100.0);
    dialog_button(shell, 1);
    run(shell, 450.0);
    assert_eq!(shell.state_name(), "login");
    run(shell, 32.0);
}

fn puzzle_menu(shell: &Shell) -> &shapez_app::puzzle_menu::PuzzleMenuScreen {
    match &shell.screen {
        Screen::PuzzleMenu(p) => p,
        _ => panic!("not on the puzzle menu"),
    }
}

#[test]
fn from_the_main_menu_through_the_login_to_the_puzzle_menu_and_back() {
    assert!(
        api::dev_token().is_none(),
        "SHAPEZ_API_TOKEN skips the token dialog this test checks"
    );
    let dir = std::env::temp_dir().join(format!("shapez-puzzle-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    run(&mut shell, 400.0);

    // No savegame at level 12: the recommendation, then the login.
    enter_login(&mut shell);
    // The spinner, "logging in" and a tip under the token form.
    let text = drawn(&mut shell);
    assert!(
        text.iter()
            .any(|s| s == &t("global.loggingIn").to_lowercase())
    );
    assert!(text.iter().any(|s| s == "api login"));
    assert!(
        text.join(" ").contains("enter the puzzle dlc api token"),
        "{text:?}"
    );
    // Escape does nothing on the login (`onBackButton() {}`) and the token
    // form has no close button.
    press_key(&mut shell, Key::Escape);
    run(&mut shell, 300.0);
    assert_eq!(shell.state_name(), "login");

    // Cancel: offline mode, then play offline.
    dialog_button(&mut shell, 0);
    assert!(shows(&mut shell, &t("dialogs.offlineMode.title")));
    dialog_button(&mut shell, 1);
    run(&mut shell, 450.0);
    assert_eq!(shell.state_name(), "puzzleMenu");
    assert!(!api::is_logged_in());

    // The official puzzles, which can't load offline.
    run(&mut shell, 32.0);
    assert_eq!(puzzle_menu(&shell).active_category(), "official");
    assert!(shows(&mut shell, &t("dialogs.puzzleLoadFailed.title")));
    assert!(shows(&mut shell, "not-logged-in"));
    dialog_button(&mut shell, 0);
    let text = drawn(&mut shell);
    assert!(text.contains(&t("puzzleMenu.noPuzzles").to_lowercase()));
    assert!(text.contains(&t("puzzleMenu.title").to_lowercase()));
    for root in ["categories", "difficulties", "account", "search"] {
        let label = t(&format!("puzzleMenu.categories.{root}")).to_lowercase();
        assert!(text.contains(&label), "{label}");
    }
    // The first root's children as sub tabs.
    let r = shell.puzzle_menu_rect("sub:2").expect("the trending tab");
    press_at(&mut shell, r);
    run(&mut shell, 32.0);
    assert_eq!(puzzle_menu(&shell).active_category(), "trending");
    dialog_button(&mut shell, 0);

    // The account root: its first child, "mine".
    let r = shell.puzzle_menu_rect("root:2").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 32.0);
    assert_eq!(puzzle_menu(&shell).active_category(), "mine");
    dialog_button(&mut shell, 0);

    // Search: the form, a term, the include completed box and enter.
    let r = shell.puzzle_menu_rect("root:3").unwrap();
    press_at(&mut shell, r);
    run(&mut shell, 32.0);
    assert_eq!(puzzle_menu(&shell).active_category(), "search");
    assert!(shell.puzzle_menu_rect("sub:0").is_none());
    dialog_button(&mut shell, 0);
    assert!(shows(&mut shell, &t("puzzleMenu.search.placeholder")));
    let r = shell.puzzle_menu_rect("search").unwrap();
    press_at(&mut shell, r);
    shell.text_input("belts");
    assert!(shows(&mut shell, "belts"));
    let r = shell.puzzle_menu_rect("select:0").unwrap();
    press_at(&mut shell, r);
    let r = shell.puzzle_menu_rect("option:3").expect("the open select");
    press_at(&mut shell, r);
    assert!(shows(&mut shell, &t("puzzleMenu.search.difficulties.hard")));
    let r = shell.puzzle_menu_rect("search").unwrap();
    press_at(&mut shell, r);
    press_key(&mut shell, Key::Enter);
    run(&mut shell, 32.0);
    assert!(shows(&mut shell, &t("dialogs.puzzleLoadFailed.title")));
    dialog_button(&mut shell, 0);

    // Load by key: the form; "/apikey" shows the (missing) token.
    let r = shell.puzzle_menu_rect("load").unwrap();
    press_at(&mut shell, r);
    assert!(shows(&mut shell, &t("dialogs.puzzleLoadShortKey.title")));
    shell.text_input("/apikey");
    dialog_button(&mut shell, 0);
    assert!(shows(&mut shell, "your api key is: null"));
    dialog_button(&mut shell, 0);

    // Create offline: the warning, then the editor.
    let r = shell.puzzle_menu_rect("create").unwrap();
    press_at(&mut shell, r);
    assert!(shows(&mut shell, &t("dialogs.puzzleCreateOffline.title")));
    dialog_button(&mut shell, 1);
    run(&mut shell, 450.0);
    assert_eq!(shell.state_name(), "game");
    assert_eq!(shell.theme_music(), Some(shapez_app::audio::Music::Puzzle));
    let Screen::Game(g) = &mut shell.screen else {
        unreachable!()
    };
    assert!(g.puzzle.is_some());
    // The editor's back button: the puzzle menu, on the category it was
    // left on.
    g.request = Some(StateRequest::PuzzleMenu {
        continue_queue: false,
    });
    run(&mut shell, 450.0);
    assert_eq!(shell.state_name(), "puzzleMenu");
    assert_eq!(puzzle_menu(&shell).active_category(), "search");
    assert!(shows(&mut shell, "belts"));
    dialog_button(&mut shell, 0);

    // Back to the main menu.
    press_key(&mut shell, Key::Escape);
    run(&mut shell, 450.0);
    assert_eq!(shell.state_name(), "menu");

    // Again, this time with a token: cancel, retry after 2 s, then a
    // token.
    enter_login(&mut shell);
    dialog_button(&mut shell, 0);
    dialog_button(&mut shell, 0);
    run(&mut shell, 1500.0);
    assert!(!shows(&mut shell, "api login"));
    run(&mut shell, 600.0);
    assert!(shows(&mut shell, "api login"));
    shell.text_input("a-token");
    // Cancel, "sign in with Steam", OK.
    dialog_button(&mut shell, 2);
    assert!(api::is_logged_in());
    assert_eq!(api::token().as_deref(), Some("a-token"));
    run(&mut shell, 450.0);
    assert_eq!(shell.state_name(), "puzzleMenu");
    let _ = std::fs::remove_dir_all(&dir);
}
