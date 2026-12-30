//! The game in a window: winit for the window and its input, wgpu for
//! drawing, the controllers, the sound. Shared by the desktop program
//! (`main.rs`) and the browser build (`crates/web`); the few things a
//! browser does differently (no blocking, files, the file picker,
//! downloads) are in [`platform`].

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen_tiled};
use shapez_render::resources::Resources;
use shapez_save::store::SaveStore;
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseScrollDelta, Touch, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::audio::Audio;
use crate::game::{Game, Savegame};
use crate::gamepad::{Button, Input, PadMapper, PadState};
use crate::input::{Key, MouseButton};
use crate::pacer::Pacer;
use crate::shell::{Shell, ShellRequest, TouchPhase, open_url};

/// How the game starts.
#[derive(Debug, Clone)]
pub struct WindowOptions {
    pub saves: PathBuf,
    /// Start a new game instead of the main menu.
    pub new_game: bool,
    /// Open the most recent game instead of the main menu.
    pub continue_game: bool,
    /// Close after this many frames (for smoke tests).
    pub frames: Option<u64>,
    /// Called at the start of every frame, which then isn't held back to
    /// the display's refresh; the window closes, saving nothing, when it
    /// answers false. For timing frames (`examples/draw_race.rs`).
    pub each_frame: Option<EachFrame>,
    /// The window's first size in physical pixels, instead of 1280 x 720
    /// logical ones.
    pub size: Option<[u32; 2]>,
}

/// See [`WindowOptions::each_frame`]: the game, and the window's size in
/// physical pixels.
pub type EachFrame = fn(&mut Shell, [u32; 2]) -> bool;

/// A file the player picked to import (`None`: cancelled), once it has
/// been read.
type Picked = Rc<RefCell<Option<Option<Result<Vec<u8>, String>>>>>;

/// The window, the GPU and the game, once the window exists.
struct Running {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    gpu: Gpu,
    renderer: SpriteRenderer,
    shell: Shell,
    /// The sound, once it may start: after the first frame on a desktop
    /// (opening the device can take longer than the frame), at the first
    /// key or click in a browser (which won't play sound before one).
    audio: Option<Audio>,
    /// Whether the surface is configured and can be drawn into.
    surface_ok: bool,
    /// The [`Shell::entered_at`] freed memory was last given back for.
    trimmed_for: Option<f64>,
    /// When to give it back once more: the sounds are prepared on a thread
    /// of their own, and a game's first seconds load what it shows.
    trim_again: Option<Instant>,
    last_frame: Instant,
    /// `app.pageVisible`: false while the window is hidden, when frames stop
    /// and the 30 fps background ticker runs the game instead.
    visible: bool,
    /// `AnimationFrame.bgLastTime`.
    last_background: Instant,
    /// When the game was last saved because the page was hidden (the
    /// browser build): the page going away right after needn't save again.
    saved_hidden: Option<Instant>,
    /// The next frame waits for this moment (the screen didn't hold the
    /// last one back): see [`Running::next_frame_at`].
    frame_due: Option<Instant>,
    frames: u64,
    /// Wheel movement since the last frame, browser sign (negative zooms
    /// in). Chromium sends at most one wheel event per frame, the deltas
    /// summed, and upstream zooms one step per event whatever its size; a
    /// trackpad's stream of small deltas would otherwise zoom a full step
    /// for each.
    wheel_delta: f64,
    /// Where the cursor moved to since the game last heard. Chromium sends
    /// at most one `mousemove` per frame (the moves coalesced), so upstream
    /// places a dragged belt run and plays its sound once per frame. A
    /// high-rate mouse sends winit hundreds of moves a second; passing each
    /// on placed tile by tile and fired up to six placement sounds in the
    /// same frame, stacked into one loud click.
    pending_cursor: Option<[f32; 2]>,
    /// `requestImportSavegame`: the loading dialog is drawn first
    /// (`waitNextFrame`), then the file picker opens.
    pick_savegame_after_frame: bool,
    picked: Picked,
    pad: Pad,
    /// Rounds frame times to the display's refreshes, as a browser's
    /// `requestAnimationFrame` times do.
    pacer: Pacer,
    /// When the display's refresh rate was last asked for while it wasn't
    /// known (some systems name the window's display only after it shows).
    refresh_asked: Instant,
}

/// The controllers (`gamepad.rs`): the one last used drives the game.
struct Pad {
    gilrs: Option<gilrs::Gilrs>,
    active: Option<gilrs::GamepadId>,
    mapper: PadMapper,
}

impl Pad {
    fn new() -> Pad {
        let gilrs = match gilrs::Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                platform::log(&format!("shapez: controllers can't be read: {e}"));
                None
            }
        };
        Pad {
            gilrs,
            active: None,
            mapper: PadMapper::new(),
        }
    }

    /// The inputs from the controllers since the last frame.
    fn poll(&mut self, dt_ms: f64, viewport: [f32; 2], mouse: Option<[f32; 2]>) -> Vec<Input> {
        let Some(gilrs) = &mut self.gilrs else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Some(gilrs::Event { id, event, .. }) = gilrs.next_event() {
            match event {
                gilrs::EventType::Disconnected if self.active == Some(id) => {
                    self.active = None;
                    out.extend(self.mapper.release_all());
                }
                gilrs::EventType::ButtonPressed(..) | gilrs::EventType::AxisChanged(..)
                    if self.active != Some(id) =>
                {
                    // Another pad takes over; let go of what the last held.
                    if self.active.is_some() {
                        out.extend(self.mapper.release_all());
                    }
                    self.active = Some(id);
                }
                _ => {}
            }
        }
        let Some(id) = self.active else {
            return out;
        };
        let pad = gilrs.gamepad(id);
        let mut state = PadState::default();
        for (button, theirs) in [
            (Button::South, gilrs::Button::South),
            (Button::East, gilrs::Button::East),
            (Button::West, gilrs::Button::West),
            (Button::North, gilrs::Button::North),
            (Button::LeftBumper, gilrs::Button::LeftTrigger),
            (Button::RightBumper, gilrs::Button::RightTrigger),
            (Button::Select, gilrs::Button::Select),
            (Button::Start, gilrs::Button::Start),
            (Button::LeftStick, gilrs::Button::LeftThumb),
            (Button::RightStick, gilrs::Button::RightThumb),
            (Button::DPadUp, gilrs::Button::DPadUp),
            (Button::DPadDown, gilrs::Button::DPadDown),
            (Button::DPadLeft, gilrs::Button::DPadLeft),
            (Button::DPadRight, gilrs::Button::DPadRight),
        ] {
            state.set(button, pad.is_pressed(theirs));
        }
        // gilrs's sticks point y up; the game's screen y points down.
        state.left_stick = [
            pad.value(gilrs::Axis::LeftStickX),
            -pad.value(gilrs::Axis::LeftStickY),
        ];
        state.right_stick = [
            pad.value(gilrs::Axis::RightStickX),
            -pad.value(gilrs::Axis::RightStickY),
        ];
        let trigger = |b| pad.button_data(b).map_or(0.0, |d| d.value());
        state.left_trigger = trigger(gilrs::Button::LeftTrigger2);
        state.right_trigger = trigger(gilrs::Button::RightTrigger2);
        out.extend(self.mapper.update(&state, dt_ms, viewport, mouse));
        out
    }
}

/// The game's event handler: run it with winit's event loop.
pub struct App {
    options: WindowOptions,
    running: Option<Running>,
    /// What stopped the game from starting, for the caller to report.
    pub error: Option<String>,
    /// The game once it has started (in a browser the GPU comes later).
    ready: Rc<RefCell<Option<Result<Running, String>>>>,
    starting: bool,
}

impl App {
    pub fn new(options: WindowOptions) -> App {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        give_large_blocks_back();
        App {
            options,
            running: None,
            error: None,
            ready: Rc::new(RefCell::new(None)),
            starting: false,
        }
    }

    fn open_window(
        event_loop: &ActiveEventLoop,
        size: Option<[u32; 2]>,
    ) -> Result<Arc<Window>, String> {
        let attributes = Window::default_attributes()
            .with_title("shapez.rs")
            .with_min_inner_size(LogicalSize::new(640.0, 360.0));
        #[cfg(not(target_arch = "wasm32"))]
        let attributes = match size {
            Some([w, h]) => attributes.with_inner_size(winit::dpi::PhysicalSize::new(w, h)),
            None => attributes.with_inner_size(LogicalSize::new(1280.0, 720.0)),
        };
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            let _ = size;
            use winit::platform::web::WindowAttributesExtWebSys;
            // A canvas of its own, sized by the page's style sheet.
            attributes.with_append(true)
        };
        event_loop
            .create_window(attributes)
            .map(Arc::new)
            .map_err(|e| format!("could not open a window: {e}"))
    }

    /// Takes the game once it has started, or reports why it couldn't.
    fn pick_up(&mut self, event_loop: &ActiveEventLoop) {
        let Some(result) = self.ready.borrow_mut().take() else {
            return;
        };
        match result {
            Ok(running) => {
                running.window.request_redraw();
                self.running = Some(running);
                #[cfg(target_arch = "wasm32")]
                web::fetch_ahead();
            }
            Err(e) => {
                platform::report_error(&e);
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }
}

/// The pictures, loaded while the GPU is set up: on a thread of their own,
/// or in a browser (which has none to spare) while it waits for the GPU.
struct LoadingAssets {
    #[cfg(not(target_arch = "wasm32"))]
    thread: std::io::Result<std::thread::JoinHandle<Result<Loaded, String>>>,
    #[cfg(target_arch = "wasm32")]
    loaded: Rc<RefCell<Option<Result<Loaded, String>>>>,
}

#[cfg(not(target_arch = "wasm32"))]
type Loaded = Assets;
/// In a browser only the sprites' picture: cut up and packed too, they'd
/// all wait for the GPU in the page's memory, which never shrinks.
#[cfg(target_arch = "wasm32")]
type Loaded = shapez_render::sprite_pack::Pack;

impl LoadingAssets {
    #[cfg(not(target_arch = "wasm32"))]
    fn load() -> Result<Loaded, String> {
        Assets::load_default().map_err(|e| format!("could not load assets: {e}"))
    }

    #[cfg(target_arch = "wasm32")]
    fn load() -> Result<Loaded, String> {
        shapez_render::sprite_pack::built_in().map_err(|e| format!("could not load assets: {e}"))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start() -> LoadingAssets {
        LoadingAssets {
            thread: std::thread::Builder::new()
                .name("shapez-assets".into())
                .spawn(LoadingAssets::load),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start() -> LoadingAssets {
        let loaded = Rc::new(RefCell::new(None));
        let slot = loaded.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let assets = LoadingAssets::load();
            *slot.borrow_mut() = Some(assets);
        });
        LoadingAssets { loaded }
    }

    /// Them, once they're loaded (or loaded now, if that never started).
    #[cfg(not(target_arch = "wasm32"))]
    fn finish(self, gpu: &Gpu, renderer: &mut SpriteRenderer) -> Result<Assets, String> {
        let loaded = match self.thread {
            Ok(thread) => thread.join().ok(),
            Err(_) => None,
        };
        let mut assets = loaded.unwrap_or_else(LoadingAssets::load)?;
        // A few shelves of sprites at a time: the driver's copies of what
        // is on its way would take as much again as all of them (and one of
        // them is kept for later uploads).
        let mut queued = 0;
        for upload in assets.atlas.take_uploads() {
            queued += upload.levels.iter().map(|l| l.data.len()).sum::<usize>();
            renderer.upload(gpu, &[upload]);
            if queued > 2 << 20 {
                gpu.flush_uploads();
                queued = 0;
            }
        }
        Ok(assets)
    }

    /// Them, their sprites sent to the GPU a couple of megabytes at a time.
    #[cfg(target_arch = "wasm32")]
    fn finish(self, gpu: &Gpu, renderer: &mut SpriteRenderer) -> Result<Assets, String> {
        let sprites = self.loaded.take().unwrap_or_else(LoadingAssets::load)?;
        Assets::load_streamed(Resources::default_source(), sprites, &mut |atlas| {
            if atlas.queued_bytes() > 2 << 20 {
                atlas.join_uploads();
                renderer.upload(gpu, &atlas.take_uploads());
                gpu.flush_uploads();
            }
        })
        .map_err(|e| format!("could not load assets: {e}"))
    }
}

/// The GPU, the renderer and the game for `window`.
async fn start(window: Arc<Window>, options: WindowOptions) -> Result<Running, String> {
    // Fetched while the GPU is asked for.
    #[cfg(target_arch = "wasm32")]
    let fetched = web::fetch_for_the_menu(&options.saves);
    let assets = LoadingAssets::start();
    // In a browser that has `navigator.gpu` but no adapter behind it (WebGPU
    // switched off or blocklisted for the GPU), a plain instance takes
    // WebGPU and then finds nothing; this one falls back to WebGL 2.
    #[cfg(target_arch = "wasm32")]
    let instance = wgpu::util::new_instance_with_webgpu_detection(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    )
    .await;
    // With the window's display connection, so OpenGL can draw into it too
    // (without one, wgpu's GL backend can't use an X11 or Wayland window,
    // and a machine with no Vulkan driver had no way to start). The
    // backends follow `WGPU_BACKEND`.
    #[cfg(not(target_arch = "wasm32"))]
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
        Box::new(window.clone()),
    ));
    let surface = instance
        .create_surface(window.clone())
        .map_err(|e| format!("could not draw into the window: {e}"))?;
    let gpu = Gpu::new(instance, Some(&surface)).await.map_err(|e| e.0)?;
    // The sprite atlas is one texture of this size. Every GPU of the last
    // fifteen years allows it, but WebGL 2's minimum is 2048: say so
    // rather than fail inside the driver.
    if gpu.max_texture_size() < ATLAS_SIZE {
        return Err(format!(
            "this graphics driver allows textures of at most {} pixels; shapez.rs needs {ATLAS_SIZE}",
            gpu.max_texture_size()
        ));
    }
    log_adapters(&gpu).await;
    let caps = surface.get_capabilities(&gpu.adapter);
    // The renderer blends like a canvas: in sRGB values, without the
    // hardware's linear conversion.
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        })
        .or_else(|| caps.formats.first().copied())
        .ok_or("the window has no usable pixel format")?;
    let view_format = format.remove_srgb_suffix();
    let size = window.inner_size();
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: size.width.max(1),
        height: size.height.max(1),
        color_space: wgpu::SurfaceColorSpace::Auto,
        present_mode: if options.each_frame.is_some() {
            wgpu::PresentMode::AutoNoVsync
        } else {
            wgpu::PresentMode::AutoVsync
        },
        desired_maximum_frame_latency: 2,
        alpha_mode: caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto),
        view_formats: if view_format != format {
            vec![view_format]
        } else {
            vec![]
        },
    };
    configure(&gpu, &surface, &config)?;
    let mut renderer = SpriteRenderer::new(&gpu, view_format, ATLAS_SIZE, ATLAS_MIPS);

    let assets = assets.finish(&gpu, &mut renderer)?;
    let dpr = window.scale_factor() as f32;
    let viewport = logical(size.width, size.height, dpr);
    let seed = (shapez_save::store::now_ms() as i64) % 1_000_000_000;
    let dir = options.saves.clone();
    let mut shell = if options.new_game {
        let mut game = Game::new_game(seed, assets, viewport, dpr);
        game.savegame = Some(Savegame {
            store: SaveStore::open(dir.clone()).map_err(|e| e.to_string())?,
            internal_id: None,
        });
        Shell::game(dir, game, seed)
    } else if options.continue_game {
        let game = Game::open_latest(dir.clone(), assets, viewport, dpr, seed)?;
        Shell::game(dir, game, seed)
    } else {
        Shell::menu(dir, assets, viewport, dpr, seed)?
    };
    #[cfg(target_arch = "wasm32")]
    let _ = wasm_bindgen_futures::JsFuture::from(fetched).await;
    shell.init_language();
    let pacer = Pacer::new(refresh_hz(&window));
    Ok(Running {
        window,
        surface,
        config,
        view_format,
        gpu,
        renderer,
        shell,
        audio: None,
        surface_ok: true,
        trimmed_for: None,
        trim_again: None,
        last_frame: Instant::now(),
        visible: true,
        last_background: Instant::now(),
        saved_hidden: None,
        frame_due: None,
        frames: 0,
        wheel_delta: 0.0,
        pending_cursor: None,
        pick_savegame_after_frame: false,
        picked: Rc::new(RefCell::new(None)),
        pad: Pad::new(),
        pacer,
        refresh_asked: Instant::now(),
    })
}

/// Configures `surface`, reporting a failure instead of panicking (a surface
/// can go away with its window).
fn configure(
    gpu: &Gpu,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&gpu.device, config);
        match pollster::block_on(scope.pop()) {
            Some(e) => Err(e.to_string()),
            None => Ok(()),
        }
    }
    // A browser can't wait for the GPU's answer; its errors show in the
    // console.
    #[cfg(target_arch = "wasm32")]
    {
        surface.configure(&gpu.device, config);
        Ok(())
    }
}

fn logical(width: u32, height: u32, dpr: f32) -> [f32; 2] {
    [width.max(1) as f32 / dpr, height.max(1) as f32 / dpr]
}

/// The game's key for a key event (`keyCode` as upstream reads it: letters
/// by the layout, digits and punctuation by position).
fn key_of(physical: PhysicalKey, logical_key: &WKey) -> Option<Key> {
    if let PhysicalKey::Code(code) = physical {
        let key = match code {
            KeyCode::Digit0 => Some(Key::Char('0')),
            KeyCode::Digit1 => Some(Key::Char('1')),
            KeyCode::Digit2 => Some(Key::Char('2')),
            KeyCode::Digit3 => Some(Key::Char('3')),
            KeyCode::Digit4 => Some(Key::Char('4')),
            KeyCode::Digit5 => Some(Key::Char('5')),
            KeyCode::Digit6 => Some(Key::Char('6')),
            KeyCode::Digit7 => Some(Key::Char('7')),
            KeyCode::Digit8 => Some(Key::Char('8')),
            KeyCode::Digit9 => Some(Key::Char('9')),
            KeyCode::Equal => Some(Key::Plus),
            KeyCode::Minus => Some(Key::Minus),
            KeyCode::Numpad0 => Some(Key::Code(96)),
            KeyCode::Numpad1 => Some(Key::Code(97)),
            KeyCode::Numpad2 => Some(Key::Code(98)),
            KeyCode::Numpad3 => Some(Key::Code(99)),
            KeyCode::Numpad4 => Some(Key::Code(100)),
            KeyCode::Numpad5 => Some(Key::Code(101)),
            KeyCode::Numpad6 => Some(Key::Code(102)),
            KeyCode::Numpad7 => Some(Key::Code(103)),
            KeyCode::Numpad8 => Some(Key::Code(104)),
            KeyCode::Numpad9 => Some(Key::Code(105)),
            KeyCode::NumpadMultiply => Some(Key::Code(106)),
            KeyCode::NumpadAdd => Some(Key::Code(107)),
            KeyCode::NumpadSubtract => Some(Key::Code(109)),
            KeyCode::NumpadDecimal => Some(Key::Code(110)),
            KeyCode::NumpadDivide => Some(Key::Code(111)),
            KeyCode::Semicolon => Some(Key::Code(186)),
            KeyCode::Comma => Some(Key::Code(188)),
            KeyCode::Period => Some(Key::Code(190)),
            KeyCode::Slash => Some(Key::Code(191)),
            KeyCode::Backquote => Some(Key::Code(192)),
            KeyCode::BracketLeft => Some(Key::Code(219)),
            KeyCode::Backslash => Some(Key::Code(220)),
            KeyCode::BracketRight => Some(Key::Code(221)),
            KeyCode::Quote => Some(Key::Code(222)),
            KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(Key::Shift),
            KeyCode::ControlLeft | KeyCode::ControlRight => Some(Key::Ctrl),
            KeyCode::AltLeft | KeyCode::AltRight => Some(Key::Alt),
            _ => None,
        };
        if key.is_some() {
            return key;
        }
    }
    match logical_key {
        WKey::Named(named) => Some(match named {
            NamedKey::Escape => Key::Escape,
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Tab => Key::Tab,
            NamedKey::ArrowUp => Key::ArrowUp,
            NamedKey::ArrowDown => Key::ArrowDown,
            NamedKey::ArrowLeft => Key::ArrowLeft,
            NamedKey::ArrowRight => Key::ArrowRight,
            NamedKey::Delete => Key::Delete,
            NamedKey::Backspace => Key::Code(8),
            NamedKey::Pause => Key::Code(19),
            NamedKey::CapsLock => Key::Code(20),
            NamedKey::PageUp => Key::Code(33),
            NamedKey::PageDown => Key::Code(34),
            NamedKey::End => Key::Code(35),
            NamedKey::Home => Key::Code(36),
            NamedKey::PrintScreen => Key::Code(44),
            NamedKey::Insert => Key::Code(45),
            NamedKey::ContextMenu => Key::Code(93),
            NamedKey::NumLock => Key::Code(144),
            NamedKey::ScrollLock => Key::Code(145),
            NamedKey::F1 => Key::Code(112),
            NamedKey::F2 => Key::F2,
            NamedKey::F3 => Key::Code(114),
            NamedKey::F4 => Key::Code(115),
            NamedKey::F5 => Key::Code(116),
            NamedKey::F6 => Key::Code(117),
            NamedKey::F7 => Key::Code(118),
            NamedKey::F8 => Key::Code(119),
            NamedKey::F9 => Key::Code(120),
            NamedKey::F10 => Key::Code(121),
            NamedKey::F11 => Key::Code(122),
            NamedKey::F12 => Key::Code(123),
            _ => return None,
        }),
        WKey::Character(s) => {
            let mut chars = s.chars();
            let c = chars.next()?;
            if chars.next().is_some() || !c.is_ascii_alphabetic() {
                return None;
            }
            Some(Key::ch(c))
        }
        _ => None,
    }
}

/// The refresh rate of the display the window is on, if it says.
fn refresh_hz(window: &Window) -> Option<f64> {
    window
        .current_monitor()
        .and_then(|m| m.refresh_rate_millihertz())
        .map(|mhz| mhz as f64 / 1000.0)
}

/// Hands memory the allocator holds but no longer uses back to the system
/// (glibc keeps it otherwise), and the pages of the built-in pictures and
/// sounds that were read. Takes 1 to 5 ms, so only where a lot was freed.
pub(crate) fn release_freed_memory() {
    #[cfg(target_os = "linux")]
    Resources::release_embedded();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    release_arenas();
}

/// Has every block of 1 MB or more go back to the system as soon as it's
/// freed. glibc gives them mappings of their own, but only until the first
/// is freed: from then on it takes blocks that large from the heap, up to
/// 32 MB, and what loading the pictures or a savegame had used stays there.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn give_large_blocks_back() {
    // SAFETY: only sets from which size on blocks are mapped.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
    }
}

/// `malloc_trim`, for every thread's part of the heap. glibc gives each
/// thread an arena of its own, and `malloc_trim` leaves the free end of all
/// but the main one alone: what the threads that read a savegame had used
/// stayed (38 MB after a factory of 100,000 buildings). An arena gives its
/// end back when a block of 64 KB or more is freed in it, so as many threads
/// as may have worked each take up one of the arenas left behind and free
/// one there.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn release_arenas() {
    use std::sync::Barrier;
    // Under `M_MMAP_THRESHOLD`, so it comes from the arena.
    const BLOCK: usize = 100 << 10;
    // SAFETY: these only set when free memory is given back and return free
    // pages; they touch nothing in use.
    unsafe {
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 20);
        libc::malloc_trim(0);
    }
    let threads = 2 * std::thread::available_parallelism().map_or(1, |n| n.get());
    let barrier = Barrier::new(threads);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                // All at once, so that no two get the same arena.
                let block = std::hint::black_box(vec![0u8; BLOCK]);
                barrier.wait();
                drop(block);
            });
        }
    });
}

/// `AnimationFrame`: a gap over a second (a stall, a hidden window) counts
/// as one 16 ms frame.
fn frame_dt(since: Instant, now: Instant) -> f64 {
    let dt = now.duration_since(since).as_secs_f64() * 1000.0;
    if dt > 1000.0 { 16.0 } else { dt }
}

/// `background_animation_frame_emittter.js`: 30 ticks a second.
const BACKGROUND_TICK: Duration = Duration::from_micros(1_000_000 / 30);

impl Running {
    /// Saves the game, logging (not stopping on) a failure.
    fn save_quietly(&mut self) {
        if let Err(e) = self.shell.save() {
            platform::log(&format!("saving failed: {e}"));
        }
    }

    /// `Application.onBackgroundFrame` → `InGameState.onBackgroundTick`:
    /// while hidden the game keeps running, undrawn.
    fn background_tick(&mut self) {
        let now = Instant::now();
        let dt = frame_dt(self.last_background, now);
        self.last_background = now;
        if self.visible {
            return;
        }
        self.flush_cursor();
        self.shell.background_frame(dt);
        if let Some(audio) = &mut self.audio {
            audio.flush();
        }
    }

    /// Sends the controller's inputs on. The system's cursor follows the
    /// pad's pointer where it can be moved; elsewhere the game draws one.
    fn poll_pad(&mut self, dt: f64) {
        let size = self.window.inner_size();
        let dpr = self.window.scale_factor() as f32;
        let viewport = logical(size.width, size.height, dpr);
        let inputs = self.pad.poll(dt, viewport, self.shell.mouse);
        if !self.shell.focused {
            return;
        }
        for input in inputs {
            if let Input::MouseMove([x, y]) = input {
                let warped = self
                    .window
                    .set_cursor_position(LogicalPosition::new(x, y))
                    .is_ok();
                self.shell.pad_pointer = (!warped).then_some([x, y]);
            }
            input.send(&mut self.shell);
        }
    }

    /// Hands the game the cursor's latest position, if it moved.
    fn flush_cursor(&mut self) {
        if let Some(pos) = self.pending_cursor.take() {
            self.shell.mouse_move(pos);
        }
    }

    /// When the next frame may start, if not right away. A browser draws
    /// at most one frame a refresh; here a frame waits for the screen
    /// (vsync), except where the screen doesn't hold frames back (vsync
    /// off in the driver, a virtual display): a frame that came back in
    /// well under a refresh then waits out the rest of it, so the game
    /// doesn't draw frames nobody sees and spin the CPU and GPU. A display
    /// whose rate isn't known yet gets a 250 Hz ceiling, not 60: taking it
    /// as 60 held a 144 Hz screen to 60 frames on systems that name the
    /// window's display late (Wayland). In the browser
    /// `requestAnimationFrame` does all this.
    fn next_frame_at(&self) -> Option<Instant> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let ms = self.pacer.reported_period().unwrap_or(1000.0 / 250.0);
        let period = Duration::from_secs_f64(ms / 1000.0);
        let due = self.last_frame + period;
        (self.last_frame.elapsed() < period.mul_f64(0.75)).then_some(due)
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        if self.pacer.reported_period().is_none()
            && now.duration_since(self.refresh_asked) > Duration::from_secs(1)
        {
            self.refresh_asked = now;
            self.pacer.set_refresh(refresh_hz(&self.window));
        }
        let dt = self.pacer.pace(frame_dt(self.last_frame, now));
        self.last_frame = now;
        self.flush_cursor();
        if self.wheel_delta != 0.0 {
            self.shell.wheel(self.wheel_delta);
            self.wheel_delta = 0.0;
        }
        self.poll_pad(dt);
        self.shell.frame(dt);
        self.shell.draw();
        if let Some(audio) = &mut self.audio {
            audio.set_volumes(
                self.shell.settings.range("soundVolume"),
                self.shell.settings.range("musicVolume"),
            );
            audio.play_music(self.shell.theme_music());
            audio.flush();
        }
        #[cfg(target_arch = "wasm32")]
        web::fetch_wanted();
        let camera = self.shell.camera();
        let atlas = &mut self.shell.assets_mut().atlas;
        let large = atlas.queued_bytes() > 4 << 20;
        let uploads = atlas.take_uploads();
        self.renderer.upload(&self.gpu, &uploads);
        drop(uploads);
        // Starting, opening a savegame (its text and values take several
        // times what the game does) and leaving a game free a lot at once.
        let entered = self.shell.entered_at();
        if large || self.trimmed_for != Some(entered) {
            self.trimmed_for = Some(entered);
            self.trim_again = Some(now + Duration::from_secs(3));
            release_freed_memory();
        } else if self.trim_again.is_some_and(|at| now >= at) {
            self.trim_again = None;
            release_freed_memory();
        }
        if let Some(export) = self.shell.take_export() {
            let image = render_offscreen_tiled(
                &self.gpu,
                &mut self.renderer,
                export.width,
                export.height,
                [0.0; 4],
                &export.camera,
                &export.list,
            );
            platform::save_screenshot(&image);
        }
        self.frames += 1;
        if self.frames == 2 && self.audio.is_none() && !cfg!(target_arch = "wasm32") {
            self.audio = Some(Audio::new(&Resources::default_source()));
        }
        if !self.surface_ok {
            return;
        }
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.view_format),
                    ..Default::default()
                });
                let mut encoder = self
                    .gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                self.renderer.draw(
                    &self.gpu,
                    &mut encoder,
                    &view,
                    [self.config.width, self.config.height],
                    [0.0, 0.0, 0.0, 1.0],
                    &camera,
                    self.shell.list(),
                );
                self.gpu.queue.submit([encoder.finish()]);
                self.window.pre_present_notify();
                self.gpu.queue.present(frame);
                // Not right away: making a pipeline waits for the GPU to
                // finish the frame, and a browser shows the frame only
                // after this returns.
                if self.frames > 10 {
                    self.renderer.make_ready();
                }
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.reconfigure();
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                // A lost surface has to be made again.
                match self.gpu.instance.create_surface(self.window.clone()) {
                    Ok(surface) => {
                        self.surface = surface;
                        self.reconfigure();
                    }
                    Err(e) => {
                        platform::log(&format!("shapez: lost the window's surface: {e}"));
                        self.surface_ok = false;
                    }
                }
            }
            _ => {}
        }
    }

    fn reconfigure(&mut self) {
        match configure(&self.gpu, &self.surface, &self.config) {
            Ok(()) => self.surface_ok = true,
            Err(e) => {
                if self.surface_ok {
                    platform::log(&format!("shapez: can't draw into the window: {e}"));
                }
                self.surface_ok = false;
            }
        }
    }
}

impl App {
    /// The browser page is going away: the game is saved unless it just
    /// was, and what the browser's database hasn't finished writing is
    /// copied where it writes at once, for the next visit to put back.
    /// `kept`: the page is put away whole and may be shown again.
    #[cfg(target_arch = "wasm32")]
    fn page_leaving(&mut self, kept: bool) {
        if let Some(r) = &mut self.running {
            let just_saved = r
                .saved_hidden
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2));
            if !just_saved {
                r.save_quietly();
            }
        }
        let copied = shapez_save::fs::rescue_unfinished(kept);
        if copied > 0 {
            platform::log(&format!(
                "page closing: {copied} file(s) still being written kept for the next visit"
            ));
        }
    }
}

impl ApplicationHandler for App {
    /// The page is put away whole (the back-forward cache; winit sends
    /// this on a `pagehide` that keeps the page): see [`App::page_leaving`].
    #[cfg(target_arch = "wasm32")]
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.page_leaving(true);
    }

    /// The page is unloading (closed, reloaded or navigated from; winit
    /// sends this on any other `pagehide`): see [`App::page_leaving`].
    #[cfg(target_arch = "wasm32")]
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.page_leaving(false);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() || self.starting {
            // A page put away whole is shown again.
            #[cfg(target_arch = "wasm32")]
            shapez_save::fs::write_rescued();
            return;
        }
        self.starting = true;
        let window = match App::open_window(event_loop, self.options.size) {
            Ok(w) => w,
            Err(e) => {
                *self.ready.borrow_mut() = Some(Err(e));
                self.pick_up(event_loop);
                return;
            }
        };
        let options = self.options.clone();
        let ready = self.ready.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            *ready.borrow_mut() = Some(pollster::block_on(start(window, options)));
            self.pick_up(event_loop);
        }
        #[cfg(target_arch = "wasm32")]
        {
            // The GPU is asked for in the background; the game is picked up
            // at the next event (the window asks for a redraw to make one).
            let poke = window.clone();
            wasm_bindgen_futures::spawn_local(async move {
                *ready.borrow_mut() = Some(start(window, options).await);
                poke.request_redraw();
            });
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        let Some(r) = &mut self.running else { return };
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause
            && r.visible
            && let Some(due) = r.frame_due
            && Instant::now() >= due
        {
            r.frame_due = None;
            event_loop.set_control_flow(ControlFlow::Wait);
            r.window.request_redraw();
        }
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause
            && !r.visible
        {
            r.background_tick();
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + BACKGROUND_TICK));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        self.pick_up(event_loop);
        let Some(r) = &mut self.running else { return };
        if r.audio.is_none()
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::Touch(..)
            )
        {
            r.audio = Some(Audio::new(&Resources::default_source()));
        }
        // Anything else the user does happens where the cursor is now.
        if !matches!(
            event,
            WindowEvent::CursorMoved { .. } | WindowEvent::RedrawRequested
        ) {
            r.flush_cursor();
        }
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                if let Err(e) = r.shell.save() {
                    platform::log(&format!("saving failed: {e}"));
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                r.config.width = size.width.max(1);
                r.config.height = size.height.max(1);
                r.reconfigure();
                let dpr = r.window.scale_factor() as f32;
                r.shell.resize(logical(size.width, size.height, dpr), dpr);
                r.pacer.set_refresh(refresh_hz(&r.window));
                r.window.request_redraw();
            }
            WindowEvent::Moved(_) => r.pacer.set_refresh(refresh_hz(&r.window)),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let size = r.window.inner_size();
                let dpr = scale_factor as f32;
                r.shell.resize(logical(size.width, size.height, dpr), dpr);
            }
            WindowEvent::Focused(focused) => r.shell.set_focused(focused),
            WindowEvent::Occluded(occluded) => {
                r.visible = !occluded;
                if let Some(audio) = &mut r.audio {
                    audio.set_visible(!occluded);
                }
                if occluded {
                    // In the browser a hidden tab may be closed, reloaded or
                    // thrown away without another word (`visibilitychange`
                    // is the last event a page is sure to get), so the game
                    // is saved now. CE doesn't (its `onAppPause` save is
                    // commented out); a desktop window gets `CloseRequested`.
                    if cfg!(target_arch = "wasm32") {
                        r.save_quietly();
                        #[cfg(target_arch = "wasm32")]
                        shapez_save::fs::write_now();
                        r.saved_hidden = Some(Instant::now());
                    }
                    r.last_background = Instant::now();
                    event_loop
                        .set_control_flow(ControlFlow::WaitUntil(Instant::now() + BACKGROUND_TICK));
                } else {
                    // Frames take over again (`onFrameEmitted`).
                    r.frame_due = None;
                    event_loop.set_control_flow(ControlFlow::Wait);
                    r.last_frame = Instant::now();
                    r.pacer.reset();
                    r.window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = key_of(event.physical_key, &event.logical_key) {
                    match event.state {
                        ElementState::Pressed => r.shell.key_down(key),
                        ElementState::Released => r.shell.key_up(key),
                    }
                }
                // The `input` event after the `keydown`: the text the key
                // typed, for a focused text box.
                if event.state == ElementState::Pressed
                    && let Some(text) = &event.text
                {
                    r.shell.text_input(text);
                }
            }
            // A touch's emulated pointer events, where the system sends
            // them, come right after it.
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. }
                if r.shell.mouse_after_touch() => {}
            WindowEvent::Touch(Touch {
                phase,
                location,
                id,
                ..
            }) => {
                let dpr = r.window.scale_factor();
                let phase = match phase {
                    winit::event::TouchPhase::Started => TouchPhase::Started,
                    winit::event::TouchPhase::Moved => TouchPhase::Moved,
                    winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => {
                        TouchPhase::Ended
                    }
                };
                r.shell.touch(
                    id,
                    phase,
                    [(location.x / dpr) as f32, (location.y / dpr) as f32],
                );
            }
            WindowEvent::CursorMoved { position, .. } => {
                let dpr = r.window.scale_factor();
                // The mouse moved: its own cursor shows again.
                r.shell.pad_pointer = None;
                r.pending_cursor = Some([(position.x / dpr) as f32, (position.y / dpr) as f32]);
            }
            WindowEvent::CursorLeft { .. } => r.shell.mouse_left(),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    _ => return,
                };
                let Some(pos) = r.shell.mouse else { return };
                match state {
                    ElementState::Pressed => r.shell.mouse_down(pos, button),
                    ElementState::Released => r.shell.mouse_up(pos, button),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // winit's positive y scrolls up, the browser's negative
                // deltaY. A line is 100 px, as in Chromium.
                r.wheel_delta -= match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64 * 100.0,
                    MouseScrollDelta::PixelDelta(p) => p.y,
                };
            }
            WindowEvent::ModifiersChanged(mods) => {
                // Catches modifiers pressed or released while another
                // window had focus.
                let state = mods.state();
                r.shell
                    .sync_modifiers(state.shift_key(), state.control_key(), state.alt_key());
            }
            // `onFrameEmitted` does nothing while the page is hidden.
            WindowEvent::RedrawRequested if !r.visible => {}
            WindowEvent::RedrawRequested => {
                if let Some(each_frame) = self.options.each_frame {
                    if !each_frame(&mut r.shell, [r.config.width, r.config.height]) {
                        event_loop.exit();
                        return;
                    }
                    r.redraw();
                    r.window.request_redraw();
                    return;
                }
                r.redraw();
                if std::mem::take(&mut r.pick_savegame_after_frame) {
                    platform::pick_savegame(&r.window, r.picked.clone());
                }
                let picked = r.picked.borrow_mut().take();
                if let Some(file) = picked {
                    r.shell.import_savegame(file);
                    r.last_frame = Instant::now();
                }
                if self.options.frames.is_some_and(|n| r.frames >= n) {
                    println!(
                        "ran {} frames, {} sprites in the last one",
                        r.frames,
                        r.shell.list().len()
                    );
                    if let Err(e) = r.shell.save() {
                        platform::log(&format!("saving failed: {e}"));
                    }
                    event_loop.exit();
                    return;
                }
                match r.next_frame_at() {
                    Some(due) => {
                        r.frame_due = Some(due);
                        event_loop.set_control_flow(ControlFlow::WaitUntil(due));
                    }
                    None => r.window.request_redraw(),
                }
            }
            _ => {}
        }
        for request in std::mem::take(&mut r.shell.requests) {
            match request {
                ShellRequest::Exit => {
                    if let Err(e) = r.shell.save() {
                        platform::log(&format!("saving failed: {e}"));
                    }
                    event_loop.exit();
                }
                ShellRequest::OpenUrl(url) => open_url(&url),
                ShellRequest::Fullscreen(on) => r
                    .window
                    .set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(None))),
                ShellRequest::OpenSavegameFile => {
                    r.pick_savegame_after_frame = true;
                    r.window.request_redraw();
                }
                ShellRequest::SaveFile { filename, bytes } => {
                    platform::save_file(&r.window, &filename, &bytes);
                }
            }
        }
    }
}

/// Whether a start failure was the browser or the machine having no way
/// to draw (no WebGPU and no WebGL 2, or a GPU that can't be used), rather
/// than anything else: the browser page then says what to try.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn is_drawing_failure(e: &str) -> bool {
    [
        "draw into the window",
        "GPU adapter",
        "graphics driver",
        "pixel format",
        "webgl2",
        "WebGPU",
    ]
    .iter()
    .any(|k| e.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_that_cant_draw_is_told_so_and_other_failures_are_not() {
        // What `start` and `Gpu::new` report.
        assert!(is_drawing_failure(
            "could not draw into the window: Failed to create surface for any enabled \
             backend: {Gl: InstanceError { message: \"canvas.getContext() returned null; \
             webgl2 not available or canvas already in use\", source: None }}"
        ));
        assert!(is_drawing_failure("no GPU adapter"));
        assert!(is_drawing_failure(
            "this graphics driver allows textures of at most 4096 pixels; shapez.rs needs 8192"
        ));
        assert!(is_drawing_failure("the window has no usable pixel format"));
        assert!(!is_drawing_failure(
            "could not load assets: missing res/logo.png"
        ));
        assert!(!is_drawing_failure("could not open a window: no canvas"));
    }

    #[test]
    fn a_frame_after_a_long_gap_counts_as_16_ms() {
        let t = Instant::now();
        assert_eq!(frame_dt(t, t + Duration::from_millis(20)), 20.0);
        assert_eq!(frame_dt(t, t + Duration::from_millis(1000)), 1000.0);
        assert_eq!(frame_dt(t, t + Duration::from_millis(5000)), 16.0);
    }
}

/// What the desktop and the browser do differently.
mod platform {
    use super::Picked;
    use shapez_render::image::Image;
    use winit::window::Window;

    /// A line for the person running the game (the terminal, or the
    /// browser's console).
    pub fn log(line: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("{line}");
        #[cfg(target_arch = "wasm32")]
        web_sys::console::log_1(&line.into());
    }

    /// Why the game couldn't start, where the player sees it.
    pub fn report_error(e: &str) {
        log(&format!("shapez: {e}"));
        #[cfg(target_arch = "wasm32")]
        super::web::show_start_error(e);
    }

    /// `openExternal("bin")`: the file picker for import, with its filter
    /// (plus shapez.rs's own files), then all files. The file, once read,
    /// goes into `picked`.
    pub fn pick_savegame(window: &Window, picked: Picked) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = rfd::FileDialog::new()
                .set_parent(window)
                .add_filter("Savegames", &["bin", "shapez"])
                .add_filter("All files", &["*"])
                .pick_file();
            let file = path.map(|path| std::fs::read(path).map_err(|e| e.to_string()));
            *picked.borrow_mut() = Some(file);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = window;
            super::web::pick_file(".bin,.shapez", picked);
        }
    }

    /// `saveExternal`: the save dialog on a desktop (its guess at the
    /// extension only takes names without a dot past the first character,
    /// so a savegame's `<name>.bin` gets just "All files"), a download in
    /// a browser.
    pub fn save_file(window: &Window, filename: &str, bytes: &[u8]) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = rfd::FileDialog::new()
                .set_parent(window)
                .set_file_name(filename)
                .add_filter("All files", &["*"])
                .save_file();
            if let Some(path) = path
                && let Err(e) = std::fs::write(&path, bytes)
            {
                log(&format!("shapez: writing {} failed: {e}", path.display()));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = window;
            super::web::download(filename, bytes);
        }
    }

    /// The base screenshot: into the downloads folder, or downloaded.
    pub fn save_screenshot(image: &Image) {
        #[cfg(not(target_arch = "wasm32"))]
        match crate::screenshot::save(image) {
            Ok(path) => log(&format!("shapez: saved the base as {}", path.display())),
            Err(e) => log(&format!("shapez: could not save the base: {e}")),
        }
        #[cfg(target_arch = "wasm32")]
        super::web::download("base.png", &image.to_png());
    }
}

#[cfg(target_arch = "wasm32")]
pub mod web;

/// One adapter as the startup log names it: name, kind, API and driver.
fn describe_adapter(info: &wgpu::AdapterInfo) -> String {
    let kind = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => "graphics card",
        wgpu::DeviceType::IntegratedGpu => "integrated graphics",
        wgpu::DeviceType::VirtualGpu => "virtual GPU",
        wgpu::DeviceType::Cpu => "software, on the CPU",
        wgpu::DeviceType::Other => "unknown kind",
    };
    let driver = [info.driver.as_str(), info.driver_info.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let driver = if driver.is_empty() {
        String::new()
    } else {
        format!(", driver {driver}")
    };
    format!("{} ({kind}, {:?}{driver})", info.name, info.backend)
}

/// Says which GPU the game draws with and, where that isn't a graphics card,
/// which others it could have used, so a fall back to integrated graphics
/// or to software drawing (slow) is plain to see. (With a card there's
/// nothing to explain, and asking every driver holds up the start.)
async fn log_adapters(gpu: &Gpu) {
    let info = gpu.adapter.get_info();
    platform::log(&format!("shapez: drawing with {}", describe_adapter(&info)));
    if info.device_type == wgpu::DeviceType::Cpu {
        platform::log(
            "shapez: this is software drawing, which is slow; the graphics driver may not be working",
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    if info.device_type != wgpu::DeviceType::DiscreteGpu {
        let others: Vec<String> = gpu
            .instance
            .enumerate_adapters(wgpu::Backends::all())
            .await
            .iter()
            .map(|a| a.get_info())
            .filter(|o| !(o.name == info.name && o.backend == info.backend))
            .map(|o| describe_adapter(&o))
            .collect();
        if !others.is_empty() {
            platform::log(&format!("shapez: also available: {}", others.join("; ")));
        }
    }
}
