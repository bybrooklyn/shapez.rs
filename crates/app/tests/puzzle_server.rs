//! The puzzle mode against a server, end to end: the Steam sign-in (its
//! button opens the server's sign-in page; the address it ends on is
//! pasted back and traded for a session token), the session kept on disk
//! and renewed every two minutes, the official list, a download, playing
//! the puzzle to its end and `trackCompleted`, then a later run that signs
//! in from the kept session without asking. A small HTTP server on
//! 127.0.0.1 stands in for api.shapez.io (`SHAPEZ_API_ENDPOINT`) and
//! answers as upstream's client expects; every request it gets is checked
//! for upstream's headers. Its own process: the token is the app's.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shapez_app::api;
use shapez_app::input::MouseButton;
use shapez_app::shell::{Screen, Shell, ShellRequest};
use shapez_render::assets::Assets;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{DrawList, Rect};

/// What the stand-in server got.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    api_key: Option<String>,
    token: Option<String>,
    content_type: Option<String>,
    body: String,
}

const API_KEY: &str = "d5c54aaa491f200709afff082c153ef2";

const META: &str = r#"{"id":7,"shortKey":"CuCuCuCu","likes":3,"downloads":10,"completions":4,"difficulty":0.2,"averageTime":40,"title":"straight line","author":"someone","completed":false}"#;

/// A producer right below its goal: it solves itself once played.
const GAME: &str = r#"{"version":1,"bounds":{"w":5,"h":4},"buildings":[{"type":"emitter","item":"CuCuCuCu","pos":{"x":0,"y":1,"r":0}},{"type":"goal","item":"CuCuCuCu","pos":{"x":0,"y":0,"r":0}}],"excludedBuildings":[]}"#;

fn reply(req: &Seen, refreshes: &mut u32) -> String {
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/v1/sso/refresh") => {
            // A sign-in token or a session token: a new session each time.
            if req.body.starts_with("sso-") || req.body.starts_with("session-") {
                *refreshes += 1;
                format!(r#"{{"token":"session-{refreshes}"}}"#)
            } else {
                r#"{"error":"invalid-token"}"#.into()
            }
        }
        _ if req
            .token
            .as_deref()
            .is_none_or(|t| !t.starts_with("session-")) =>
        {
            r#"{"error":"not-logged-in"}"#.into()
        }
        ("GET", "/v1/puzzles/list/official") => format!("[{META}]"),
        ("GET", "/v1/puzzles/download/7") => format!(r#"{{"meta":{META},"game":{GAME}}}"#),
        ("POST", "/v1/puzzles/complete/7") => r#"{"success":true}"#.into(),
        _ => r#"{"error":"not-found"}"#.into(),
    }
}

/// Serves until the test ends; returns its address and its log.
fn serve() -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    std::thread::spawn(move || {
        let mut refreshes = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let (mut len, mut api_key, mut token, mut content_type) = (0, None, None, None);
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                let v = v.trim().to_string();
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => len = v.parse().unwrap(),
                    "x-api-key" => api_key = Some(v),
                    "x-token" => token = Some(v),
                    "content-type" => content_type = Some(v),
                    _ => {}
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let req = Seen {
                method,
                path,
                api_key,
                token,
                content_type,
                body: String::from_utf8(body).unwrap(),
            };
            let out = reply(&req, &mut refreshes);
            seen.lock().unwrap().push(req);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                out.len()
            );
        }
    });
    (addr, log)
}

fn run(shell: &mut Shell, ms: f64) {
    let mut left = ms;
    while left > 0.0 {
        shell.frame(16.0);
        left -= 16.0;
    }
}

/// Frames (and real time, for the server's replies) until `done`.
fn run_until(shell: &mut Shell, what: &str, done: impl Fn(&mut Shell) -> bool) {
    let start = Instant::now();
    while !done(shell) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waited for {what}"
        );
        shell.frame(16.0);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn press_at(shell: &mut Shell, r: Rect) {
    let (x, y) = r.center();
    shell.mouse_move([x, y]);
    shell.mouse_down([x, y], MouseButton::Left);
    shell.mouse_up([x, y], MouseButton::Left);
}

fn dialog_button(shell: &mut Shell, index: usize) {
    let r = shell.dialog_rect(index, false).expect("a dialog button");
    press_at(shell, r);
}

fn enter_login(shell: &mut Shell) {
    let r = shell.menu_rect("puzzle").expect("the puzzle button");
    press_at(shell, r);
    run(shell, 1100.0);
    dialog_button(shell, 1);
    run(shell, 450.0);
    assert_eq!(shell.state_name(), "login");
    run(shell, 32.0);
}

fn puzzle_hud_rect(shell: &mut Shell, name: &str) -> Option<Rect> {
    let Screen::Game(g) = &mut shell.screen else {
        return None;
    };
    let mut list = DrawList::default();
    let canvas = Canvas::new(&mut list, &mut g.assets, g.camera, g.dpr);
    g.puzzle.as_ref()?.rect_of(&canvas, &g.world, name)
}

#[test]
fn signs_in_with_steam_lists_downloads_plays_and_reports_a_puzzle() {
    let (addr, log) = serve();
    // SAFETY: set before any other thread reads the environment.
    unsafe {
        std::env::set_var("SHAPEZ_API_ENDPOINT", &addr);
        std::env::remove_var("SHAPEZ_API_TOKEN");
    }
    let dir = std::env::temp_dir().join(format!("shapez-puzzle-server-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    run(&mut shell, 400.0);
    enter_login(&mut shell);

    // "Sign in with Steam" opens the server's sign-in page and leaves the
    // form up for the address.
    shell.requests.clear();
    dialog_button(&mut shell, 1);
    assert!(
        shell.requests.iter().any(
            |r| matches!(r, ShellRequest::OpenUrl(u) if *u == format!("{addr}/v1/noauth/steam-sso"))
        ),
        "{:?}",
        shell.requests
    );
    assert!(shell.dialog_input_rect().is_some(), "the form is back");
    shell.text_input("https://shapez.io/?steam_sso_auth_token=sso-abc%3D&utm=x");
    dialog_button(&mut shell, 2);
    run_until(&mut shell, "the puzzle menu", |s| {
        s.state_name() == "puzzleMenu"
    });
    assert_eq!(api::token().as_deref(), Some("session-1"));
    let file = api::session_file(&dir);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "session-1");
    {
        let log = log.lock().unwrap();
        let r = &log[0];
        assert_eq!(
            (r.method.as_str(), r.path.as_str()),
            ("POST", "/v1/sso/refresh")
        );
        assert_eq!(r.body, "sso-abc=");
        assert_eq!(r.content_type, None, "the token is posted bare");
    }

    // The official list comes from the server, with the session token.
    run_until(&mut shell, "the list", |s| match &s.screen {
        Screen::PuzzleMenu(p) => p.shown_puzzles().len() == 1,
        _ => false,
    });
    // Its card downloads the puzzle and plays it.
    run(&mut shell, 300.0);
    let card = shell
        .puzzle_menu_rect("puzzle:0")
        .expect("the puzzle's card");
    press_at(&mut shell, card);
    run_until(&mut shell, "the puzzle", |s| s.state_name() == "game");
    // It solves itself: the completion screen, then "back to menu" reports
    // it (`trackCompleted`).
    run_until(&mut shell, "the completion screen", |s| {
        puzzle_hud_rect(s, "menu").is_some()
    });
    run(&mut shell, 1500.0);
    let menu = puzzle_hud_rect(&mut shell, "menu").unwrap();
    press_at(&mut shell, menu);
    run_until(&mut shell, "the report", |_| {
        log.lock()
            .unwrap()
            .iter()
            .any(|r| r.path == "/v1/puzzles/complete/7")
    });
    run_until(&mut shell, "the puzzle menu again", |s| {
        s.state_name() == "puzzleMenu"
    });

    // Every call but the sign-in carried upstream's key and the session.
    for r in log.lock().unwrap().iter() {
        assert_eq!(r.api_key.as_deref(), Some(API_KEY), "{r:?}");
        if r.path != "/v1/sso/refresh" {
            assert_eq!(r.token.as_deref(), Some("session-1"), "{r:?}");
            assert_eq!(r.content_type.as_deref(), Some("application/json"), "{r:?}");
        }
    }
    let paths: Vec<String> = log.lock().unwrap().iter().map(|r| r.path.clone()).collect();
    for p in [
        "/v1/puzzles/list/official",
        "/v1/puzzles/download/7",
        "/v1/puzzles/complete/7",
    ] {
        assert!(paths.iter().any(|x| x == p), "{p} in {paths:?}");
    }
    let complete = log
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.path == "/v1/puzzles/complete/7")
        .cloned()
        .unwrap();
    assert!(
        complete.body.contains("\"time\"") && complete.body.contains("\"liked\""),
        "{complete:?}"
    );

    // Two minutes on, the session is renewed and kept.
    run(&mut shell, 121_000.0);
    run_until(&mut shell, "the renewal", |_| {
        api::token().as_deref() == Some("session-2")
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "session-2");

    // A later run signs in from the kept session, with no form.
    api::end_session();
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    run(&mut shell, 400.0);
    enter_login(&mut shell);
    run_until(&mut shell, "the puzzle menu", |s| {
        s.state_name() == "puzzleMenu"
    });
    assert_eq!(api::token().as_deref(), Some("session-3"));

    // A session the server refuses is forgotten, and the form asks again.
    api::end_session();
    std::fs::write(&file, "expired").unwrap();
    let assets = Assets::load_default().unwrap();
    let mut shell = Shell::menu(PathBuf::from(&dir), assets, [1280.0, 720.0], 1.0, 7).unwrap();
    run(&mut shell, 400.0);
    enter_login(&mut shell);
    run_until(&mut shell, "the refusal", |s| {
        s.dialog_rect(0, false).is_some()
    });
    assert!(!file.exists(), "the refused session is forgotten");
    assert!(!api::is_logged_in());
    dialog_button(&mut shell, 0);
    run(&mut shell, 100.0);
    assert!(shell.dialog_input_rect().is_some(), "the token form again");
    let _ = std::fs::remove_dir_all(&dir);
}
