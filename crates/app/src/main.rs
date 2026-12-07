//! The game window: `shapez [--saves DIR] [--new | --continue]`.
//!
//! `shapez --bench [SIDE] [TICKS]` runs the headless benchmark instead (no
//! window): a factory of SIDE x SIDE belt loops, timed over TICKS logic
//! ticks. `shapez --bench-ops SIDE` prints the same build as the oracle's
//! scenario ops, for `tools/bench/upstream_bench.mjs`.
//!
//! Opens on the main menu with the savegames in the saves folder (`--new`
//! starts a new game there instead, `--continue` the most recent one), runs
//! the game loop at the display's refresh rate and saves when the window
//! closes.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use shapez_app::audio::Audio;
use shapez_app::game::{Game, Savegame};
use shapez_app::gamepad::{Button, Input, PadMapper, PadState};
use shapez_app::input::{Key, MouseButton};
use shapez_app::shell::{Shell, ShellRequest, TouchPhase, open_url};
use shapez_render::assets::{ATLAS_MIPS, ATLAS_SIZE, Assets};
use shapez_render::gpu::{Gpu, SpriteRenderer, render_offscreen_tiled};
use shapez_render::resources::Resources;
use shapez_save::store::SaveStore;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseScrollDelta, Touch, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId};

struct Options {
    saves: PathBuf,
    new_game: bool,
    continue_game: bool,
    /// Close after this many frames (for smoke tests).
    frames: Option<u64>,
}

fn options() -> Result<Options, String> {
    let mut saves = shapez_save::store::default_saves_dir();
    let mut new_game = false;
    let mut continue_game = false;
    let mut frames = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--saves" => saves = Some(args.next().ok_or("--saves needs a folder")?.into()),
            "--new" => new_game = true,
            "--continue" => continue_game = true,
            "--frames" => {
                frames = Some(
                    args.next()
                        .and_then(|n| n.parse().ok())
                        .ok_or("--frames needs a number")?,
                )
            }
            "-h" | "--help" => {
                println!("usage: shapez [--saves DIR] [--new | --continue]");
                println!("       shapez --bench [SIDE] [TICKS]   (headless benchmark)");
                println!("       shapez --bench-ops [SIDE]       (the benchmark's build as JSON)");
                println!("       shapez --repair FILE            (repair a damaged savegame file)");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Options {
        saves: saves.ok_or("no folder for savegames; pass --saves DIR")?,
        new_game,
        continue_game,
        frames,
    })
}

/// The window, the GPU and the game, once the window exists.
struct Running {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    gpu: Gpu,
    renderer: SpriteRenderer,
    shell: Shell,
    audio: Audio,
    /// Whether the surface is configured and can be drawn into.
    surface_ok: bool,
    last_frame: Instant,
    /// `app.pageVisible`: false while the window is hidden, when frames stop
    /// and the 30 fps background ticker runs the game instead.
    visible: bool,
    /// `AnimationFrame.bgLastTime`.
    last_background: Instant,
    frames: u64,
    /// Wheel movement since the last frame, browser sign (negative zooms
    /// in). Chromium sends at most one wheel event per frame, the deltas
    /// summed, and upstream zooms one step per event whatever its size; a
    /// trackpad's stream of small deltas would otherwise zoom a full step
    /// for each.
    wheel_delta: f64,
    /// `requestImportSavegame`: the loading dialog is drawn first
    /// (`waitNextFrame`), then the file picker opens.
    pick_savegame_after_frame: bool,
    pad: Pad,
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
                eprintln!("shapez: controllers can't be read: {e}");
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

struct App {
    options: Options,
    running: Option<Running>,
    error: Option<String>,
}

impl App {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<Running, String> {
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("shapez.rs")
                        .with_inner_size(LogicalSize::new(1280.0, 720.0))
                        .with_min_inner_size(LogicalSize::new(640.0, 360.0)),
                )
                .map_err(|e| format!("could not open a window: {e}"))?,
        );
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("could not draw into the window: {e}"))?;
        let gpu = pollster::block_on(Gpu::new(instance, Some(&surface))).map_err(|e| e.0)?;
        let info = gpu.adapter.get_info();
        eprintln!("shapez: drawing with {} ({:?})", info.name, info.backend);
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
            present_mode: wgpu::PresentMode::AutoVsync,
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
        let renderer = SpriteRenderer::new(&gpu, view_format, ATLAS_SIZE, ATLAS_MIPS);

        let assets = Assets::load_default().map_err(|e| format!("could not load assets: {e}"))?;
        let dpr = window.scale_factor() as f32;
        let viewport = logical(size.width, size.height, dpr);
        let seed = (shapez_save::store::now_ms() as i64) % 1_000_000_000;
        let dir = self.options.saves.clone();
        let shell = if self.options.new_game {
            let mut game = Game::new_game(seed, assets, viewport, dpr);
            game.savegame = Some(Savegame {
                store: SaveStore::open(dir.clone()).map_err(|e| e.to_string())?,
                internal_id: None,
            });
            Shell::game(dir, game, seed)
        } else if self.options.continue_game {
            let game = Game::open_latest(dir.clone(), assets, viewport, dpr, seed)?;
            Shell::game(dir, game, seed)
        } else {
            Shell::menu(dir, assets, viewport, dpr, seed)?
        };
        let mut shell = shell;
        shell.init_language();
        Ok(Running {
            window,
            surface,
            config,
            view_format,
            gpu,
            renderer,
            shell,
            audio: Audio::new(&Resources::default_source()),
            surface_ok: true,
            last_frame: Instant::now(),
            visible: true,
            last_background: Instant::now(),
            frames: 0,
            wheel_delta: 0.0,
            pick_savegame_after_frame: false,
            pad: Pad::new(),
        })
    }
}

/// Configures `surface`, reporting a failure instead of panicking (a surface
/// can go away with its window).
fn configure(
    gpu: &Gpu,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> Result<(), String> {
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(&gpu.device, config);
    match pollster::block_on(scope.pop()) {
        Some(e) => Err(e.to_string()),
        None => Ok(()),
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

/// `AnimationFrame`: a gap over a second (a stall, a hidden window) counts
/// as one 16 ms frame.
fn frame_dt(since: Instant, now: Instant) -> f64 {
    let dt = now.duration_since(since).as_secs_f64() * 1000.0;
    if dt > 1000.0 { 16.0 } else { dt }
}

/// `background_animation_frame_emittter.js`: 30 ticks a second.
const BACKGROUND_TICK: Duration = Duration::from_micros(1_000_000 / 30);

impl Running {
    /// `Application.onBackgroundFrame` → `InGameState.onBackgroundTick`:
    /// while hidden the game keeps running, undrawn.
    fn background_tick(&mut self) {
        let now = Instant::now();
        let dt = frame_dt(self.last_background, now);
        self.last_background = now;
        if self.visible {
            return;
        }
        self.shell.background_frame(dt);
        self.audio.flush();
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

    fn redraw(&mut self) {
        let now = Instant::now();
        let dt = frame_dt(self.last_frame, now);
        self.last_frame = now;
        if self.wheel_delta != 0.0 {
            self.shell.wheel(self.wheel_delta);
            self.wheel_delta = 0.0;
        }
        self.poll_pad(dt);
        self.shell.frame(dt);
        self.shell.draw();
        self.audio.set_volumes(
            self.shell.settings.range("soundVolume"),
            self.shell.settings.range("musicVolume"),
        );
        self.audio.play_music(self.shell.theme_music());
        self.audio.flush();
        let camera = self.shell.camera();
        let uploads = self.shell.assets_mut().atlas.take_uploads();
        self.renderer.upload(&self.gpu, &uploads);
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
            match shapez_app::screenshot::save(&image) {
                Ok(path) => eprintln!("shapez: saved the base as {}", path.display()),
                Err(e) => eprintln!("shapez: could not save the base: {e}"),
            }
        }
        self.frames += 1;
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
                        eprintln!("shapez: lost the window's surface: {e}");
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
                    eprintln!("shapez: can't draw into the window: {e}");
                }
                self.surface_ok = false;
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        match self.start(event_loop) {
            Ok(running) => {
                running.window.request_redraw();
                self.running = Some(running);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        let Some(r) = &mut self.running else { return };
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause
            && !r.visible
        {
            r.background_tick();
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + BACKGROUND_TICK));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.running else { return };
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                if let Err(e) = r.shell.save() {
                    eprintln!("saving failed: {e}");
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                r.config.width = size.width.max(1);
                r.config.height = size.height.max(1);
                r.reconfigure();
                let dpr = r.window.scale_factor() as f32;
                r.shell.resize(logical(size.width, size.height, dpr), dpr);
                r.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let size = r.window.inner_size();
                let dpr = scale_factor as f32;
                r.shell.resize(logical(size.width, size.height, dpr), dpr);
            }
            WindowEvent::Focused(focused) => r.shell.set_focused(focused),
            WindowEvent::Occluded(occluded) => {
                r.visible = !occluded;
                r.audio.set_visible(!occluded);
                if occluded {
                    r.last_background = Instant::now();
                    event_loop
                        .set_control_flow(ControlFlow::WaitUntil(Instant::now() + BACKGROUND_TICK));
                } else {
                    // Frames take over again (`onFrameEmitted`).
                    event_loop.set_control_flow(ControlFlow::Wait);
                    r.last_frame = Instant::now();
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
                r.shell
                    .mouse_move([(position.x / dpr) as f32, (position.y / dpr) as f32]);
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
                r.redraw();
                if std::mem::take(&mut r.pick_savegame_after_frame) {
                    // `openExternal("bin")`: its filter (plus shapez.rs's own
                    // files), then all files.
                    let picked = rfd::FileDialog::new()
                        .set_parent(&r.window)
                        .add_filter("Savegames", &["bin", "shapez"])
                        .add_filter("All files", &["*"])
                        .pick_file();
                    let file = picked.map(|path| std::fs::read(path).map_err(|e| e.to_string()));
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
                        eprintln!("saving failed: {e}");
                    }
                    event_loop.exit();
                    return;
                }
                r.window.request_redraw();
            }
            _ => {}
        }
        for request in std::mem::take(&mut r.shell.requests) {
            match request {
                ShellRequest::Exit => {
                    if let Err(e) = r.shell.save() {
                        eprintln!("saving failed: {e}");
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
                    // `saveExternal`: its guess at the extension only takes
                    // names without a dot past the first character, so a
                    // savegame's `<name>.bin` gets just "All files".
                    let picked = rfd::FileDialog::new()
                        .set_parent(&r.window)
                        .set_file_name(&filename)
                        .add_filter("All files", &["*"])
                        .save_file();
                    if let Some(path) = picked
                        && let Err(e) = std::fs::write(&path, &bytes)
                    {
                        eprintln!("shapez: writing {} failed: {e}", path.display());
                    }
                }
            }
        }
    }
}

/// `shapez --repair FILE`: loads a savegame file (shapez.rs's text or
/// upstream's), repairing what can be, and writes the result next to it as
/// `NAME-repaired.shapez`, saying what was changed.
fn repair(file: Option<&str>) -> Result<(), String> {
    let path = std::path::Path::new(file.ok_or("--repair needs a savegame file")?);
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let loaded = shapez_save::store::load_file(path, &bytes, 60.0).map_err(|e| e.to_string())?;
    if loaded.report.is_empty() {
        println!("{} is sound; nothing to repair", path.display());
        return Ok(());
    }
    for line in &loaded.report {
        println!("- {line}");
    }
    let data = shapez_save::SavegameData {
        dump: Some(loaded.world.to_dump(&loaded.extras)),
        last_update: shapez_save::store::now_ms(),
        mods: Vec::new(),
    };
    let stem = path
        .file_stem()
        .map_or("savegame".into(), |s| s.to_string_lossy());
    let out = path.with_file_name(format!("{stem}-repaired.{}", shapez_save::text::EXTENSION));
    std::fs::write(&out, shapez_save::text::to_text(&data))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote {}", out.display());
    Ok(())
}

/// `--bench`, `--bench-ops` and `--repair`, which run without a window;
/// returns whether one of them ran.
fn headless() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, default: u64| -> u64 {
        args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default)
    };
    match args.first().map(String::as_str) {
        Some("--bench") => {
            let report = shapez_sim::bench::run(num(1, 30) as i32, num(2, 3000));
            println!("{report}");
            true
        }
        Some("--repair") => {
            if let Err(e) = repair(args.get(1).map(String::as_str)) {
                eprintln!("shapez: {e}");
                std::process::exit(1);
            }
            true
        }
        Some("--bench-ops") => {
            println!(
                "{}",
                shapez_sim::bench::to_json(&shapez_sim::bench::build(num(1, 30) as i32))
            );
            true
        }
        _ => false,
    }
}

fn main() {
    if headless() {
        return;
    }
    let options = match options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("shapez: {e}");
            std::process::exit(2);
        }
    };
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("shapez: no display: {e}");
            std::process::exit(1);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        options,
        running: None,
        error: None,
    };
    let result = event_loop.run_app(&mut app);
    let error = app.error.take();
    // Dropping the game waits for its savegame writes.
    drop(app);
    if let Err(e) = result {
        eprintln!("shapez: {e}");
        std::process::exit(1);
    }
    if let Some(e) = error {
        eprintln!("shapez: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_after_a_long_gap_counts_as_16_ms() {
        let t = Instant::now();
        assert_eq!(frame_dt(t, t + Duration::from_millis(20)), 20.0);
        assert_eq!(frame_dt(t, t + Duration::from_millis(1000)), 1000.0);
        assert_eq!(frame_dt(t, t + Duration::from_millis(5000)), 16.0);
    }
}
