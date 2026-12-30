//! The browser's file picker and downloads, and the pictures fetched
//! after the start.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use shapez_render::resources::Resources;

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

/// Has the browser fetch the pictures the browser build leaves out of the
/// module ([`Resources::fetched_names`], copied next to the page by
/// `tools/web/build.sh`) into its cache, one after another in the
/// background, so each is there at once when it's wanted
/// ([`fetch_wanted_pictures`]). The page itself keeps none of them: they
/// are 13 MB, and a visit shows a few. The first tutorial animations come
/// first (a new game shows one at once), then the buildings' pictures.
pub fn cache_left_out_pictures() {
    let mut names = Resources::fetched_names().to_vec();
    if names.is_empty() {
        return;
    }
    names.sort_by_key(|n| (!n.contains("/1_"), !n.contains("building_tutorials/"), *n));
    wasm_bindgen_futures::spawn_local(async move {
        let mut failed = 0;
        for name in names {
            // Read to its end, as only a whole answer is cached.
            if fetch_buffer(name).await.is_none() {
                failed += 1;
            }
        }
        if failed > 0 {
            web_sys::console::warn_1(
                &format!(
                    "shapez.rs: {failed} picture(s) couldn't be fetched (is res/ next to the page?)"
                )
                .into(),
            );
        }
    });
}

/// Fetches the left-out pictures the game asked for since the last frame.
pub fn fetch_wanted_pictures() {
    for name in Resources::take_wanted() {
        wasm_bindgen_futures::spawn_local(async move {
            Resources::store_fetched(name, fetch_bytes(name).await);
        });
    }
}

/// Fetches the fonts for Chinese, Japanese and Korean text
/// ([`shapez_render::fallback::FETCHED_FONTS`], copied under `fonts/` next
/// to the page by `tools/web/build.sh`), the current language's first;
/// text in them shows as boxes until its font has arrived.
pub fn fetch_fallback_fonts() {
    use shapez_render::fallback;
    wasm_bindgen_futures::spawn_local(async move {
        for name in fallback::fetched_fonts_in_order() {
            match fetch_bytes(&format!("fonts/{name}")).await {
                Some(bytes) => fallback::add_font(bytes),
                None => web_sys::console::warn_1(
                    &format!(
                        "shapez.rs: couldn't fetch fonts/{name} (is fonts/ next to the page?)"
                    )
                    .into(),
                ),
            }
        }
    });
}

/// The bytes at `url` (relative to the page), if it answers 200.
async fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let buffer = fetch_buffer(url).await?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// [`fetch_bytes`], left outside the module's memory.
async fn fetch_buffer(url: &str) -> Option<wasm_bindgen::JsValue> {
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
    JsFuture::from(response.array_buffer().ok()?).await.ok()
}
