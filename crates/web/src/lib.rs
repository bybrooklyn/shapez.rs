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
            each_frame: None,
            size: None,
        }));
    }

    /// `shapez --bench SIDE TICKS` in the page, for measuring the
    /// browser: call it from the console as
    /// `(await import("./shapez_web.js")).bench(30, 3000)`. It also times
    /// what a save does inside its frame, the rest of its work, which the
    /// frames after it share, and loading that save.
    #[wasm_bindgen]
    pub fn bench(side: i32, ticks: u32) -> String {
        use shapez_sim::bench;
        use web_time::Instant;
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let mut world = shapez_sim::World::new(1234, 60.0, Default::default());
        let t = Instant::now();
        for op in &bench::build(side) {
            bench::apply(&mut world, op);
        }
        let build_ms = ms(t);
        let t = Instant::now();
        for _ in 0..ticks {
            world.tick();
        }
        let tick_ms = ms(t) / f64::from(ticks.max(1));
        let t = Instant::now();
        let snapshot = world.snapshot(&Default::default());
        let save_ms = ms(t);
        let t = Instant::now();
        let mut packer = shapez_save::packed::Packer::new(snapshot, 0.0, Vec::new());
        let (mut steps, mut longest_ms) = (1, 0.0f64);
        let mut step = Instant::now();
        while packer.step() {
            steps += 1;
            longest_ms = longest_ms.max(ms(step));
            step = Instant::now();
        }
        let file = packer.finish();
        let pack_ms = ms(t);
        let t = Instant::now();
        let loaded = shapez_save::store::load_file("bench".as_ref(), &file, 60.0);
        let load_ms = ms(t);
        let same = loaded.is_ok_and(|l| l.world.entities.len() == world.entities.len());
        format!(
            "side {side}: {buildings} buildings\n\
             build and fill: {build_ms:.0} ms\n\
             {ticks} ticks: {tick_ms:.3} ms a tick\n\
             state hash: {hash:016x}\n\
             save: {save_ms:.1} ms in its frame, then {pack_ms:.1} ms in {steps} steps \
             (the longest {longest_ms:.1} ms), {kb:.1} kB\n\
             load: {load_ms:.1} ms{note}",
            buildings = world.entities.len(),
            hash = bench::state_hash(&world),
            kb = file.len() as f64 / 1000.0,
            note = if same { "" } else { " (FAILED)" },
        )
    }

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console, js_name = error)]
        fn web_sys_log(s: &str);
    }
}
