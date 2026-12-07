//! The browser's file picker and downloads.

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
