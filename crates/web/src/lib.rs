//! shapez.rs in the browser. `tools/web/build.sh` builds this crate for
//! `wasm32-unknown-unknown` and binds it with `wasm-bindgen`; `index.html`
//! next to it loads the module, which opens the game in a canvas filling
//! the page. Savegames and settings live in the page's IndexedDB (see
//! `shapez_save::fs`), read before the game starts. On other targets the
//! crate is empty.

#[cfg(target_arch = "wasm32")]
mod web {
    use shapez_app::window::{App, WindowOptions};
    use wasm_bindgen::prelude::*;
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::platform::web::EventLoopExtWebSys;

    /// The folder the savegames are kept under (a key prefix, really).
    const SAVES: &str = "/shapez.rs/saves";

    #[wasm_bindgen(start)]
    pub fn start() {
        std::panic::set_hook(Box::new(|info| {
            // The page's stack holds the Rust functions' names, for a report.
            if let Ok(error) = js_sys::Reflect::get(&js_sys::global(), &"Error".into()) {
                let _ = js_sys::Reflect::set(&error, &"stackTraceLimit".into(), &40.into());
            }
            let stack = js_sys::Reflect::get(&js_sys::Error::new(""), &"stack".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            web_sys_log(&format!("shapez.rs panicked: {info}\n{stack}"));
        }));
        // The saved files are read first: the game reads them as files.
        wasm_bindgen_futures::spawn_local(async {
            shapez_save::fs::open_web_storage().await;
            run();
        });
    }

    fn run() {
        let event_loop = match EventLoop::new() {
            Ok(l) => l,
            Err(e) => {
                web_sys_log(&format!("shapez.rs: no event loop: {e}"));
                return;
            }
        };
        event_loop.set_control_flow(ControlFlow::Wait);
        event_loop.spawn_app(App::new(WindowOptions {
            saves: SAVES.into(),
            new_game: false,
            continue_game: false,
            frames: None,
        }));
    }

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console, js_name = error)]
        fn web_sys_log(s: &str);
    }
}
