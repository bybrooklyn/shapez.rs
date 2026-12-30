//! The browser's file picker and downloads, and the files left out of the
//! module, fetched after the start or when they're needed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use shapez_render::resources::Resources;
use shapez_render::{fallback, translations};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::Picked;

/// `link.download = name; link.click()` on a blob of `bytes`.
pub fn download(name: &str, bytes: &[u8]) {
    let result = (|| -> Option<()> {
        let window = web_sys::window()?;
        let document = window.document()?;
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("application/octet-stream");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
        let link: web_sys::HtmlAnchorElement =
            document.create_element("a").ok()?.dyn_into().ok()?;
        link.set_href(&url);
        link.set_download(name);
        link.click();
        web_sys::Url::revoke_object_url(&url).ok()
    })();
    if result.is_none() {
        web_sys::console::log_1(&format!("shapez: could not download {name}").into());
    }
}

/// The page's message when the game can't start: what happened in plain
/// words, what to try, and the error itself for a report. Replaces the
/// canvas, which would otherwise stay blank.
pub fn show_start_error(e: &str) {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (title, advice) = if super::is_drawing_failure(e) {
        (
            "shapez.rs can't draw in this browser",
            "It needs WebGPU or WebGL 2, and neither is available here. Any \
             up-to-date Chrome, Edge, Firefox or Safari has them: if yours is \
             one, check that hardware (graphics) acceleration is turned on in \
             its settings, then reload the page.",
        )
    } else {
        (
            "shapez.rs could not start",
            "Reloading the page may help. Your saved games are kept in this \
             browser and aren't lost.",
        )
    };
    let html = format!(
        "<div style=\"max-width:36em;margin:15vh auto;padding:0 1.5em;color:#eee;\
         font:16px/1.5 sans-serif\"><h1 style=\"font-size:1.5em;font-weight:normal\">\
         {title}</h1><p>{advice}</p><p style=\"color:#999;font-size:0.85em\">{}</p></div>",
        escape(e)
    );
    if let Some(body) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.body())
    {
        body.set_inner_html(&html);
    }
}

/// An `<input type="file">` picker; the chosen file's bytes go into
/// `picked` once read (`None` when the picker is closed without one).
pub fn pick_file(accept: &str, picked: Picked) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        *picked.borrow_mut() = Some(None);
        return;
    };
    let Some(input) = document
        .create_element("input")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        *picked.borrow_mut() = Some(None);
        return;
    };
    input.set_type("file");
    input.set_accept(accept);
    let on_change = {
        let input = input.clone();
        let picked = picked.clone();
        Closure::<dyn FnMut()>::new(move || {
            let file = input.files().and_then(|files| files.get(0));
            let picked = picked.clone();
            match file {
                None => *picked.borrow_mut() = Some(None),
                Some(file) => wasm_bindgen_futures::spawn_local(async move {
                    let read = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await;
                    let result = read
                        .map(|buffer| js_sys::Uint8Array::new(&buffer).to_vec())
                        .map_err(|e| format!("{e:?}"));
                    *picked.borrow_mut() = Some(Some(result));
                }),
            }
        })
    };
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    let on_cancel = {
        let picked = picked.clone();
        Closure::<dyn FnMut()>::new(move || *picked.borrow_mut() = Some(None))
    };
    let _ = input.add_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
    on_cancel.forget();
    input.click();
}

/// Files fetched at once. (A browser sends more over HTTP/2, but the game
/// has the connection's first use.)
const AT_ONCE: usize = 4;

/// How long a file that couldn't be fetched is left alone.
const RETRY: Duration = Duration::from_secs(5);

/// The files being fetched: names as in [`Resources::fetched_names`], or
/// `fonts/` and one of [`fallback::FETCHED_FONTS`].
#[derive(Default)]
struct Fetches {
    waiting: VecDeque<String>,
    /// Waiting or on their way.
    asked: HashSet<String>,
    active: usize,
    failed: HashMap<String, web_time::Instant>,
}

thread_local! {
    static FETCHES: RefCell<Fetches> = RefCell::default();
}

/// Fetches `name` after what was asked for already, or before it
/// (`now`), unless it's here, asked for or has just failed.
fn ask(name: &str, now: bool) {
    let here = !name.starts_with("fonts/") && !Resources::is_on_its_way(name);
    FETCHES.with_borrow_mut(|f| {
        if here || f.failed.get(name).is_some_and(|at| at.elapsed() < RETRY) {
            return;
        }
        if !f.asked.insert(name.to_string()) {
            if !now {
                return;
            }
            // Waiting its turn: it goes first now.
            let Some(at) = f.waiting.iter().position(|w| w == name) else {
                return;
            };
            f.waiting.remove(at);
        }
        if now {
            f.waiting.push_front(name.to_string());
        } else {
            f.waiting.push_back(name.to_string());
        }
    });
    fetch_next();
}

/// Starts fetching what waits, [`AT_ONCE`] at a time.
fn fetch_next() {
    while let Some(name) = FETCHES.with_borrow_mut(|f| {
        if f.active >= AT_ONCE {
            return None;
        }
        let name = f.waiting.pop_front()?;
        f.active += 1;
        Some(name)
    }) {
        wasm_bindgen_futures::spawn_local(async move {
            let bytes = fetch_bytes(&name).await;
            let failed = bytes.is_none();
            if let Some(bytes) = bytes {
                store(&name, bytes);
            }
            FETCHES.with_borrow_mut(|f| {
                f.active -= 1;
                f.asked.remove(&name);
                if failed {
                    f.failed.insert(name.clone(), web_time::Instant::now());
                }
            });
            if failed {
                web_sys::console::warn_1(
                    &format!("shapez.rs: couldn't fetch {name} (is it next to the page?)").into(),
                );
            }
            fetch_next();
        });
    }
}

fn store(name: &str, bytes: Vec<u8>) {
    match name.strip_prefix("fonts/") {
        Some(_) => fallback::add_font(bytes),
        None => Resources::store_fetched(name, bytes),
    }
}

/// Waits for what the menu's first frame needs that isn't in the module:
/// the strings of the language the game starts in and, for Chinese,
/// Japanese and Korean, their font. (Without them, if they can't be
/// fetched: the menu is in English then.) The menu's puzzle picture is
/// asked for too, but not waited for.
pub fn fetch_for_the_menu(dir: &std::path::Path) -> js_sys::Promise {
    let id = crate::shell::starting_language(dir);
    let mut names = Vec::new();
    if translations::is_on_its_way(&id) {
        names.extend(translations::language_path(&id));
    }
    if let Some(file) = translations::language_file(&id)
        && fallback::needs_cjk_font(&file)
    {
        names.push(format!("fonts/{}", fallback::cjk_font(&file)));
    }
    ask("res/ui/puzzle_460x215_15.png", true);
    let fetches = js_sys::Array::new();
    for name in names {
        fetches.push(&wasm_bindgen_futures::future_to_promise(async move {
            if let Some(bytes) = fetch_bytes(&name).await {
                store(&name, bytes);
            }
            Ok(wasm_bindgen::JsValue::UNDEFINED)
        }));
    }
    js_sys::Promise::all(&fetches)
}

/// Once the menu shows: fetches what a player soon needs, in that order.
/// (The rest is fetched when it's asked for: see [`fetch_wanted`].)
pub fn fetch_ahead() {
    use crate::audio::Sound;
    // The sounds of a new game's first minutes, the smaller first; the
    // tutorial's first animations; the video; the longer sounds.
    let long = [
        Sound::LevelComplete,
        Sound::BadgeNotification,
        Sound::DestroyBuilding,
    ];
    for sound in Sound::ALL.iter().filter(|s| !long.contains(s)) {
        ask(&sound.path(), false);
    }
    for name in Resources::fetched_names() {
        if name.contains("interactive_tutorial.noinline/1_1") || name.ends_with(".pack") {
            ask(name, false);
        }
    }
    for sound in long {
        ask(&sound.path(), false);
    }
}

/// Fetches the files the last frame would have drawn or played had they
/// been here; call it every frame.
pub fn fetch_wanted() {
    for name in Resources::take_wanted() {
        ask(name, true);
    }
    if let Some(font) = fallback::take_wanted_font() {
        ask(&format!("fonts/{font}"), true);
    }
}

/// The bytes at `url` (relative to the page), if it answers 200.
async fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window()?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
        .await
        .ok()?
        .dyn_into()
        .ok()?;
    if !response.ok() {
        return None;
    }
    let buffer = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}
