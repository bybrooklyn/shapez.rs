//! The game loop around one savegame: input in, a draw list out. The window
//! (`main.rs`) and the scripted play tests drive it the same way.

use std::collections::HashSet;
use std::path::PathBuf;

use shapez_render::assets::Assets;
use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::DrawList;
use shapez_render::format::format_big_number_full;
use shapez_render::scene::{Scene, Theme, ViewSettings};
use shapez_render::strings::dialogs as T;
use shapez_save::{AppSettings, SaveStore};
use shapez_sim::geometry::Vec2;
use shapez_sim::map::Layer;
use shapez_sim::save::SaveExtras;
use shapez_sim::{Improvements, Rotation, World};

use crate::api;
use crate::audio::{self, Sound};
use crate::blueprint_placer::BlueprintPlacer;
use crate::color_blind;
use crate::constant_signal;
use crate::controls::{CameraControls, ControlPrefs, MoveKeys};
use crate::debug_info::{DebugInfo, Meter};
use crate::dialogs::{Answer, Dialogs, Form, Purpose, Validator};
use crate::hud::{self, Hud, HudAction, NotificationKind, Placing};
use crate::input::{Key, MouseButton, bindings};
use crate::layer_preview;
use crate::mass_select::{MassAction, MassSelector};
use crate::placer::{MAP_OVERVIEW_MIN_ZOOM, Mods, Placer};
use crate::puzzle_hud::{AfterCompletion, PuzzleAction, PuzzleHud};
use crate::screenshot;
use crate::settings_menu::{MenuButton, SettingsMenu};
use crate::shape_tooltip;
use crate::statistics::Statistics;
use crate::waypoints;
use crate::wire_info;
use crate::{miner_highlight, tutorial_overlay};
use shapez_render::translations::t;

/// The simulation's tick rate (`globalConfig.defaultUpdateRate` at 60 Hz).
pub const TICK_RATE: f64 = 60.0;

/// How much of a frame the browser spends on writing a save (the desktop
/// does that on another thread).
const SAVE_WORK_PER_FRAME: std::time::Duration = std::time::Duration::from_millis(2);

/// `autosaveInterval` "two_minutes" (the default), in seconds.
pub const AUTOSAVE_SECONDS: f64 = 120.0;

/// What the app settings change in a running game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GamePrefs {
    /// `autosaveInterval` in seconds; `None` is "disabled".
    pub autosave_seconds: Option<f64>,
    /// `disableCutDeleteWarnings`.
    pub disable_cut_delete_warnings: bool,
    /// `enableColorBlindHelper`.
    pub color_blind_helper: bool,
    /// `shapeTooltipAlwaysOn`.
    pub shape_tooltip_always_on: bool,
}

impl Default for GamePrefs {
    fn default() -> Self {
        GamePrefs {
            autosave_seconds: Some(AUTOSAVE_SECONDS),
            disable_cut_delete_warnings: false,
            color_blind_helper: false,
            shape_tooltip_always_on: false,
        }
    }
}

/// Another screen the game wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateRequest {
    /// `goToSettings()`.
    Settings,
    /// `goBackToMenu()`.
    Menu,
    /// `goToKeybindings()` (the level 5 dialog's button).
    Keybindings,
    /// `goBackToMenu()` from a puzzle: the puzzle menu, with the queue of
    /// next puzzles to continue (`continueQueue`) or not.
    PuzzleMenu { continue_queue: bool },
}

/// How a puzzle game was started (`gameModeId` and `gameModeParameters`).
#[derive(Debug, Clone)]
pub enum PuzzleCreation {
    /// `puzzleEdit`: a new puzzle in the editor.
    Edit,
    /// `puzzlePlay`: the puzzle and the ids queued after it.
    Play(Box<shapez_sim::puzzle::PuzzleFull>, Vec<i64>),
}

/// Where a game is kept.
pub struct Savegame {
    pub store: SaveStore,
    /// `None` until the first save creates the file.
    pub internal_id: Option<String>,
}

/// One running game.
pub struct Game {
    pub world: World,
    pub extras: SaveExtras,
    pub camera: Camera,
    pub controls: CameraControls,
    pub placer: Placer,
    pub mass: MassSelector,
    /// `HUDBlueprintPlacer`.
    pub blueprints: BlueprintPlacer,
    pub hud: Hud,
    /// `HUDModalDialogs`.
    pub dialogs: Dialogs,
    /// `HUDSettingsMenu`: the pause menu.
    pub settings_menu: SettingsMenu,
    pub statistics: Statistics,
    /// A screen the game asks to go to (`goToSettings`, `goBackToMenu`),
    /// for the app to act on.
    pub request: Option<StateRequest>,
    /// The time the canvas froze at while rendering is paused
    /// (`shouldPauseRendering`).
    paused_render: Option<f64>,
    pub scene: Scene,
    pub assets: Assets,
    pub list: DrawList,
    /// A list for canvases that only measure (HUD hit tests).
    scratch: DrawList,
    pub savegame: Option<Savegame>,
    /// Physical pixels per logical pixel.
    pub dpr: f32,
    pub mouse: Option<[f32; 2]>,
    /// Whether the window has focus (screen-edge panning).
    pub focused: bool,
    pressed: HashSet<Key>,
    /// Real time since the game started, in seconds (`time.realtimeNow()`).
    pub realtime: f64,
    last_save: f64,
    pub prefs: GamePrefs,
    /// The system clipboard, kept open so what we copied stays there (on
    /// X11 the owner has to keep serving it). `None` until first used or
    /// where there is none.
    clipboard: Option<crate::clipboard::Clipboard>,
    /// What `copyWireValue` last wrote to the clipboard.
    pub copied: Option<String>,
    /// `HUDWaypoints`' markers on the map overview.
    pub markers: waypoints::Overlay,
    /// `HUDDebugInfo` (F4).
    pub debug_info: DebugInfo,
    /// `DynamicTickrate`'s tick and frame timing.
    pub meter: Meter,
    /// A base screenshot (F3) for the window to render and save.
    pub export: Option<screenshot::Export>,
    /// Where the marker being named goes (`requestSaveMarker`'s center).
    marker_center: [f32; 2],
    /// The puzzle modes' HUD parts (`None` in the regular game).
    pub puzzle: Option<PuzzleHud>,
    /// The puzzle game's `creationPayload`, to start it again (from the
    /// settings, which reload the state).
    pub creation: Option<PuzzleCreation>,
    /// A puzzle API call in flight (behind a loading dialog) and what
    /// follows it.
    api: Option<(ApiOp, api::Pending)>,
    /// The review's `setTimeout(..., 750)`: when its simulation runs.
    review_at: Option<f64>,
    /// The submit form's title and short key, for its retry.
    submit_retry: (String, String),
}

/// What a puzzle API call was for.
#[derive(Debug, Clone)]
enum ApiOp {
    /// `doSubmitPuzzle(title, shortKey)`.
    Submit { title: String, short_key: String },
    /// `reportPuzzle()`'s `apiReportPuzzle`.
    Report,
    /// `trackCompleted(liked, time)`, then what the completion screen
    /// asked for.
    Complete(AfterCompletion),
}

/// `Math.random()`.
pub(crate) fn math_random() -> f64 {
    (shapez_save::fs::random_u64() >> 11) as f64 / (1u64 << 53) as f64
}

impl Game {
    /// A new game with `seed`, or `world` and `extras` from a savegame.
    pub fn new(
        world: World,
        extras: SaveExtras,
        assets: Assets,
        viewport: [f32; 2],
        dpr: f32,
        savegame: Option<Savegame>,
    ) -> Game {
        let mut world = world;
        // InGameState's `stage5FirstUpdate`: one logic update before the
        // game starts, without advancing the clock, which fills the caches
        // drawing relies on (a miner's mined item, belt paths' acceptors).
        world.update_logic();
        let mut camera = Camera::new(viewport);
        camera.center = [extras.camera.center.x as f32, extras.camera.center.y as f32];
        camera.zoom = extras.camera.zoom_level as f32;
        let hud = Hud::new(&world);
        let realtime = extras.realtime_seconds;
        let mut game = Game {
            world,
            extras,
            camera,
            controls: CameraControls::default(),
            placer: Placer::new(),
            mass: MassSelector::default(),
            blueprints: BlueprintPlacer::default(),
            dialogs: Dialogs::default(),
            settings_menu: SettingsMenu::default(),
            statistics: Statistics::default(),
            request: None,
            paused_render: None,
            hud,
            scene: Scene::new(),
            assets,
            list: DrawList::default(),
            scratch: DrawList::default(),
            savegame,
            dpr,
            mouse: None,
            focused: true,
            pressed: HashSet::new(),
            realtime,
            last_save: realtime,
            prefs: GamePrefs::default(),
            clipboard: None,
            copied: None,
            markers: waypoints::Overlay::default(),
            debug_info: DebugInfo::default(),
            meter: Meter::default(),
            export: None,
            marker_center: [0.0, 0.0],
            puzzle: None,
            creation: None,
            api: None,
            review_at: None,
            submit_retry: (String::new(), String::new()),
        };
        game.refresh_camera_limits();
        game
    }

    /// The camera's `getMinimumZoom`, `getMaximumZoom` and `getCameraBounds`
    /// for this game's mode. Called again whenever the puzzle zone changes.
    pub fn refresh_camera_limits(&mut self) {
        let mode = &self.world.mode;
        let t = shapez_render::camera::TILE_SIZE;
        self.controls.limits = crate::controls::CameraLimits {
            min_zoom: mode.minimum_zoom() as f32,
            max_zoom: mode.maximum_zoom() as f32,
            bounds: mode.camera_bounds().map(|r| {
                [
                    r.x as f32 * t,
                    r.y as f32 * t,
                    r.w as f32 * t,
                    r.h as f32 * t,
                ]
            }),
        };
        self.controls.clamp_zoom_level(&mut self.camera);
        self.controls.clamp_to_bounds(&mut self.camera);
    }

    /// `requestSaveMarker`: names a new marker at `center` (world pixels),
    /// or renames or deletes waypoint `edit`.
    fn request_save_marker(&mut self, center: [f32; 2], edit: Option<usize>) {
        self.marker_center = center;
        waypoints::request_save_marker(
            &mut self.dialogs,
            &self.extras.waypoints,
            edit,
            self.realtime,
        );
    }

    /// `HUDWaypoints.onMouseDown` (a camera down pre-handler): on the
    /// overview a left click on a marker moves there, a right click edits
    /// it (the hub's plays the error sound), a right click elsewhere makes
    /// a marker there.
    fn waypoint_mouse_down(&mut self, pos: [f32; 2], button: MouseButton) -> bool {
        let overview = self.map_overview();
        let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
        let hit = self
            .mouse
            .and_then(|m| waypoints::intersected(&canvas, &self.extras.waypoints, m, overview));
        if let Some(i) = hit {
            let w = self.extras.waypoints[i].clone();
            match button {
                MouseButton::Left => {
                    audio::play_ui(Sound::UiClick);
                    self.apply(Some(HudAction::MoveTo {
                        center: [w.center.x as f32, w.center.y as f32],
                        zoom: w.zoom_level as f32,
                        layer: w.layer,
                    }));
                }
                MouseButton::Right => {
                    if waypoints::deletable(&w) {
                        audio::play_ui(Sound::UiClick);
                        self.request_save_marker(self.camera.center, Some(i));
                    } else {
                        audio::play_ui(Sound::UiError);
                    }
                }
                _ => {}
            }
            return true;
        }
        if button == MouseButton::Right && overview {
            let (wx, wy) = self.camera.screen_to_world(pos[0], pos[1]);
            self.request_save_marker([wx, wy], None);
            return true;
        }
        false
    }

    /// Applies the app settings to this game: the placer's and the camera's
    /// options, the autosave interval, the vignette, the cut and delete
    /// warnings and the tick rate (`dynamicTickrate.setTickRate(desiredFps)`).
    pub fn apply_settings(&mut self, settings: &AppSettings) {
        let s = &mut self.placer.settings;
        s.always_multiplace = settings.bool("alwaysMultiplace");
        s.rotation_by_building = settings.bool("rotationByBuilding");
        s.clear_cursor_on_delete_while_placing = settings.bool("clearCursorOnDeleteWhilePlacing");
        s.pick_miner_on_patch = settings.bool("pickMinerOnPatch");
        self.controls.prefs = ControlPrefs {
            scroll_wheel_sensitivity: settings.scroll_wheel_sensitivity() as f32,
            movement_speed: settings.movement_speed() as f32,
            zoom_to_cursor: settings.bool("zoomToCursor"),
            mouse_pan: settings.bool("enableMousePan"),
        };
        self.prefs = GamePrefs {
            autosave_seconds: settings.autosave_seconds(),
            disable_cut_delete_warnings: settings.bool("disableCutDeleteWarnings"),
            color_blind_helper: settings.bool("enableColorBlindHelper"),
            shape_tooltip_always_on: settings.bool("shapeTooltipAlwaysOn"),
        };
        let dark = settings.enum_id("theme") == "dark";
        // vignette_overlay.scss hides it in the dark theme ("too many
        // artifacts").
        self.hud.vignette = settings.bool("vignette") && !dark;
        self.hud.offer_hints = settings.bool("offerHints");
        self.hud.dark = dark;
        self.hud.compact_building_info = settings.bool("compactBuildingInfo");
        self.dialogs.dark = dark;
        self.statistics.dark = dark;
        self.settings_menu.dark = dark;
        self.assets.item_theme = if dark {
            shapez_render::shapes::ItemTheme::DARK
        } else {
            shapez_render::shapes::ItemTheme::LIGHT
        };
        self.assets
            .set_low_quality(settings.bool("lowQualityTextures"));
        self.world.enable_tunnel_smartplace = settings.bool("enableTunnelSmartplace");
        self.world.simplified_belts = settings.bool("simplifiedBelts");
        self.scene.settings = ViewSettings {
            tile_grid: !settings.bool("disableTileGrid"),
            chunk_borders: settings.bool("displayChunkBorders"),
            low_quality_map_resources: settings.bool("lowQualityMapResources"),
            map_resources_scale: settings.range("mapResourcesScale") as f32,
            simplified_belts: settings.bool("simplifiedBelts"),
            theme: if dark { Theme::DARK } else { Theme::LIGHT },
        };
        let fps = settings.desired_fps();
        if self.world.mode.fixed_tickrate().is_none()
            && self.world.tickrate.current_tick_rate != fps
        {
            self.world.tickrate.set_tick_rate(fps);
        }
    }

    /// A fresh game (`World::new_game` with upstream's starting state).
    pub fn new_game(seed: i64, assets: Assets, viewport: [f32; 2], dpr: f32) -> Game {
        let world = World::new_game(seed, TICK_RATE, Improvements::default());
        let mut extras = SaveExtras::default();
        // Upstream centers a new game's camera on the hub area at the zoom
        // that fits the window.
        extras.camera.zoom_level = Camera::initial_zoom(viewport) as f64;
        Game::new(world, extras, assets, viewport, dpr, None)
    }

    /// A new puzzle in the editor (`gameModeId: puzzleEdit`): an empty 8 by
    /// 6 zone, the camera on its center.
    pub fn new_puzzle_edit(assets: Assets, viewport: [f32; 2], dpr: f32) -> Game {
        let world = World::new_puzzle(0, shapez_sim::GameMode::puzzle_edit());
        let mut game = Game::new_puzzle(world, None, Vec::new(), assets, viewport, dpr);
        game.creation = Some(PuzzleCreation::Edit);
        game
    }

    /// A downloaded puzzle to play (`gameModeId: puzzlePlay`), with the ids
    /// of the puzzles queued after it. A puzzle that doesn't load hands the
    /// assets back with upstream's error (`failed-to-place-goal`, ...).
    pub fn new_puzzle_play(
        puzzle: shapez_sim::puzzle::PuzzleFull,
        next_puzzles: Vec<i64>,
        assets: Assets,
        viewport: [f32; 2],
        dpr: f32,
    ) -> Result<Game, Box<(Assets, String)>> {
        let creation = PuzzleCreation::Play(Box::new(puzzle.clone()), next_puzzles.clone());
        let excluded = puzzle.game.excluded();
        let mut world = World::new_puzzle(0, shapez_sim::GameMode::puzzle_play(&excluded));
        if let Err(e) = puzzle.game.load_into(&mut world) {
            return Err(Box::new((assets, e)));
        }
        let mut game = Game::new_puzzle(
            world,
            Some(puzzle.meta),
            next_puzzles,
            assets,
            viewport,
            dpr,
        );
        game.creation = Some(creation);
        Ok(game)
    }

    fn new_puzzle(
        world: World,
        meta: Option<shapez_sim::puzzle::PuzzleMeta>,
        next_puzzles: Vec<i64>,
        assets: Assets,
        viewport: [f32; 2],
        dpr: f32,
    ) -> Game {
        let mut extras = SaveExtras::default();
        extras.camera.zoom_level = Camera::initial_zoom(viewport) as f64;
        // `initNewGame` returns before placing the hub and moving the camera
        // when the mode has no hub: the camera stays on (0, 0), the zone's
        // center, and there's no hub waypoint (puzzles have no waypoints).
        extras.camera.center = Vec2::new(0.0, 0.0);
        extras.waypoints.clear();
        let mut game = Game::new(world, extras, assets, viewport, dpr, None);
        game.puzzle = Some(PuzzleHud::new(meta, next_puzzles));
        game
    }

    /// Opens the most recent savegame in `dir`, or starts a new game there.
    pub fn open_latest(
        dir: PathBuf,
        assets: Assets,
        viewport: [f32; 2],
        dpr: f32,
        seed: i64,
    ) -> Result<Game, String> {
        let store = SaveStore::open(dir).map_err(|e| e.to_string())?;
        let latest = store
            .savegames()
            .iter()
            .max_by(|a, b| a.last_update.total_cmp(&b.last_update))
            .map(|m| m.internal_id.clone());
        let Some(id) = latest else {
            let mut game = Game::new_game(seed, assets, viewport, dpr);
            game.savegame = Some(Savegame {
                store,
                internal_id: None,
            });
            return Ok(game);
        };
        let loaded = store.load(&id, TICK_RATE).map_err(|e| e.to_string())?;
        let mut game = Game::new(
            loaded.world,
            loaded.extras,
            assets,
            viewport,
            dpr,
            Some(Savegame {
                store,
                internal_id: Some(id),
            }),
        );
        game.show_load_report(&loaded.report);
        Ok(game)
    }

    /// Tells the player what loading the savegame took (a repair, a
    /// backup), if anything.
    pub fn show_load_report(&mut self, report: &[String]) {
        if report.is_empty() {
            return;
        }
        let mut text = String::from(
            "This savegame was damaged. The game repaired it; the damaged file is kept \
             with the savegame's backups.<br><br>",
        );
        for line in report {
            text.push_str("- ");
            text.push_str(&plain_text(line));
            text.push_str("<br>");
        }
        self.dialogs
            .show_info(Purpose::Info, "Savegame repaired", &text, self.realtime);
    }

    /// Waits for the savegame writes to reach the disk (before quitting).
    pub fn flush_saves(&self) -> Result<(), String> {
        match &self.savegame {
            Some(sg) => sg.store.flush().map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    /// Ends the game, handing back what outlives it: the assets and where
    /// it was saved.
    pub fn into_parts(self) -> (Assets, Option<Savegame>) {
        // Nothing gives the browser's writes their share of a frame once
        // the game is gone.
        if cfg!(target_arch = "wasm32")
            && let Err(e) = self.flush_saves()
        {
            eprintln!("saving failed: {e}");
        }
        (self.assets, self.savegame)
    }

    pub fn resize(&mut self, viewport: [f32; 2], dpr: f32) {
        self.camera.viewport = viewport;
        self.dpr = dpr;
    }

    /// The placement modifiers held, each by its binding's key.
    fn mods(&self) -> Mods {
        let held = |k: Key| self.pressed.contains(&k);
        Mods {
            lock_belt_direction: held(bindings::lock_belt_direction()),
            place_multiple: held(bindings::place_multiple()),
            rotate_inverse: held(bindings::rotate_inverse_modifier()),
            disable_auto_orientation: held(bindings::placement_disable_auto_orientation()),
            place_inverse: held(bindings::place_inverse()),
        }
    }

    fn map_overview(&self) -> bool {
        self.camera.zoom < MAP_OVERVIEW_MIN_ZOOM
    }

    fn camera_animating(&self) -> bool {
        self.controls.desired_center.is_some() || self.controls.desired_zoom.is_some()
    }

    /// `HUDWiresOverlay.switchLayers` (E): to the wires layer once the
    /// wires are unlocked, back to the regular layer always, then
    /// `editModeChanged`.
    pub fn switch_layers(&mut self) {
        let layer = match self.world.current_layer {
            Layer::Regular => {
                if self
                    .world
                    .hub_goals
                    .is_reward_unlocked(shapez_sim::Reward::WiresPainterAndLevers)
                {
                    Layer::Wires
                } else {
                    Layer::Regular
                }
            }
            Layer::Wires => Layer::Regular,
        };
        self.world.current_layer = layer;
        // `editModeChanged`: the mass selector clears, a blueprint or a
        // building of the other layer leaves the hand.
        self.mass.clear_selection();
        self.blueprints.on_edit_mode_changed(layer);
        if self.placer.current().is_some_and(|b| b.layer() != layer) {
            self.apply(Some(HudAction::Select(None)));
        }
    }

    /// `HUDWiresOverlay.copyWireValue` (Z): the value of the wire or the
    /// constant signal under the mouse, as its copyable key.
    pub fn copy_wire_value(&mut self) {
        if self.world.current_layer != Layer::Wires {
            return;
        }
        let Some(m) = self.mouse else { return };
        let (tx, ty) = self.camera.screen_to_tile(m[0], m[1]);
        let Some(id) = self.world.map.layer_content_xy(tx, ty, Layer::Wires) else {
            return;
        };
        let entity = self.world.entities.get(id).expect("map entity");
        let mut value = None;
        if let Some(wire) = entity.wire()
            && let Some(net) = wire.linked_network
        {
            let network = self.world.wires.network(net);
            if network.has_value() {
                value = network.current_value;
            }
        }
        if let Some(signal) = entity.constant_signal() {
            value = signal;
        }
        audio::play_ui(if value.is_some() {
            audio::Sound::Copy
        } else {
            audio::Sound::UiError
        });
        let text = value.map(|v| v.as_copyable_key()).unwrap_or_default();
        self.copy_text(text);
    }

    /// `navigator.clipboard.writeText(text)`.
    fn copy_text(&mut self, text: String) {
        if self.clipboard.is_none() {
            self.clipboard = crate::clipboard::Clipboard::new().ok();
        }
        if let Some(clipboard) = &mut self.clipboard {
            let _ = clipboard.set_text(text.clone());
        }
        self.copied = Some(text);
    }

    /// `HUDLeverToggle.downPreHandler`: a click on a lever (on either layer)
    /// flips it. Upstream's right-click delete there checks the tracked
    /// state object rather than its value, so it never runs; the click is
    /// still taken.
    fn lever_toggle(&mut self, pos: [f32; 2], button: MouseButton) -> bool {
        let (tx, ty) = self.camera.screen_to_tile(pos[0], pos[1]);
        let Some(id) = self.world.map.layer_content_xy(tx, ty, Layer::Regular) else {
            return false;
        };
        let entity = self.world.entities.get_mut(id).expect("map entity");
        let Some(toggled) = entity.lever_mut() else {
            return false;
        };
        match button {
            MouseButton::Left => {
                *toggled = !*toggled;
                true
            }
            MouseButton::Right => true,
            _ => false,
        }
    }

    /// Text typed on the keyboard (the `input` events of a focused text
    /// box).
    pub fn text_input(&mut self, text: &str) {
        if self.dialogs.is_open() {
            self.dialogs.text_input(text, self.realtime);
        }
    }

    /// A focused form text box's keys, with the clipboard (Ctrl+C, X, V);
    /// whether the key was one.
    fn form_edit_key(&mut self, key: Key) -> bool {
        let ctrl = self.pressed.contains(&Key::Ctrl);
        let shift = self.pressed.contains(&Key::Shift);
        self.dialogs
            .edit_key(key, ctrl, shift, &mut self.clipboard, self.realtime)
    }

    /// `HUDConstantSignalEdit.downPreHandler`: a left click on a constant
    /// signal on the wires layer edits it.
    fn edit_constant_signal_at(&mut self, pos: [f32; 2], button: MouseButton) -> bool {
        if self.world.current_layer != Layer::Wires || button != MouseButton::Left {
            return false;
        }
        let (tx, ty) = self.camera.screen_to_tile(pos[0], pos[1]);
        let Some(id) = self.world.map.layer_content_xy(tx, ty, Layer::Wires) else {
            return false;
        };
        if self
            .world
            .entities
            .get(id)
            .is_none_or(|e| e.constant_signal().is_none())
        {
            return false;
        }
        constant_signal::open(
            &mut self.dialogs,
            &self.world,
            &self.extras.pinned_shapes,
            id,
            false,
            self.realtime,
        );
        true
    }

    /// `entityManuallyPlaced` listeners after the placer placed: a new
    /// constant signal asks for its value (cancel deletes it again).
    fn on_manually_placed(&mut self) {
        for id in std::mem::take(&mut self.placer.events.manually_placed) {
            if self
                .world
                .entities
                .get(id)
                .is_some_and(|e| e.constant_signal().is_some())
            {
                constant_signal::open(
                    &mut self.dialogs,
                    &self.world,
                    &self.extras.pinned_shapes,
                    id,
                    true,
                    self.realtime,
                );
            }
        }
    }

    fn apply(&mut self, action: Option<HudAction>) {
        match action {
            Some(HudAction::Select(building)) => {
                self.placer.set_current(building, &self.world);
                self.hud.on_selection_changed(&self.world.mode, building);
            }
            Some(HudAction::MoveTo {
                center,
                zoom,
                layer,
            }) => {
                // `moveToWaypoint` sets the layer directly (no
                // `editModeChanged`).
                self.world.current_layer = layer;
                self.controls.move_to(center, zoom);
            }
            Some(HudAction::EditWaypoint(i)) => {
                self.request_save_marker(self.camera.center, Some(i));
            }
            Some(HudAction::SetVariant(variant)) => {
                self.placer.set_variant(variant);
            }
            Some(HudAction::CopyShapeKey(shape)) => self.copy_text(shape.to_short_key()),
            Some(HudAction::LevelClosed) => self.after_level_closed(),
            Some(HudAction::OpenSettingsMenu) => {
                self.settings_menu.show(&self.world, self.realtime);
            }
            Some(HudAction::OpenStatistics) => {
                self.statistics
                    .show(&self.world, &self.extras, self.realtime);
            }
            Some(HudAction::Save) => {
                if let Err(e) = self.save() {
                    eprintln!("saving failed: {e}");
                }
            }
            Some(HudAction::SetLocked(building, locked)) => {
                // `toggleBuildingLock`: locking destroys every placed copy
                // and clears the placer if it holds that building.
                self.world.set_building_locked(building, locked);
                if locked && self.placer.current() == Some(building) {
                    self.placer.set_current(None, &self.world);
                    self.hud.on_selection_changed(&self.world.mode, None);
                }
            }
            None => {}
        }
    }

    /// `doSave()`: writes the savegame (creating it the first time).
    pub fn save(&mut self) -> Result<(), String> {
        self.extras.camera.center =
            Vec2::new(self.camera.center[0] as f64, self.camera.center[1] as f64);
        self.extras.camera.zoom_level = self.camera.zoom as f64;
        self.extras.realtime_seconds = self.realtime;
        let Some(sg) = &mut self.savegame else {
            return Err("this game has no savegame folder".into());
        };
        match &sg.internal_id {
            Some(id) => sg
                .store
                .save(id, &self.world, &self.extras)
                .map_err(|e| e.to_string())?,
            None => {
                let id = sg
                    .store
                    .create(&self.world, &self.extras)
                    .map_err(|e| e.to_string())?;
                sg.internal_id = Some(id);
            }
        }
        self.last_save = self.realtime;
        self.hud.on_game_saved(self.realtime);
        Ok(())
    }

    // ---- keyboard --------------------------------------------------------

    /// A key went down (repeats included).
    pub fn key_down(&mut self, key: Key) {
        let repeat = !self.pressed.insert(key);
        let mods = self.mods();
        // An open dialog's input receiver is on top: it takes every key.
        // A focused text box edits first (held keys repeat there).
        if self.dialogs.is_open() {
            if self.form_edit_key(key) {
                return;
            }
            if !repeat && let Some(answer) = self.dialogs.key_down(key) {
                self.on_dialog_answer(answer);
            }
            return;
        }
        if self.settings_menu.visible {
            if !repeat && key == bindings::back() {
                self.settings_menu.close();
            }
            return;
        }
        // `HUDShapeViewer`'s input receiver goes on top: only `back` (it
        // closes the viewer) does anything.
        if self.hud.shape_viewer.is_some() {
            if !repeat && key == bindings::back() {
                self.hud.shape_viewer = None;
            }
            return;
        }
        if self.statistics.visible {
            if !repeat
                && (key == bindings::back()
                    || key == bindings::menu_close()
                    || key == bindings::menu_open_stats())
            {
                self.statistics.close();
            }
            return;
        }
        // The level-complete screens take all keys.
        if self.hud.unlock.is_some() || self.puzzle.as_ref().is_some_and(PuzzleHud::blocking) {
            return;
        }
        if self.hud.shop_open {
            if !repeat
                && (key == bindings::back()
                    || key == bindings::menu_close()
                    || key == bindings::menu_open_shop())
            {
                self.hud.close_shop();
            }
            return;
        }
        if repeat {
            return;
        }
        let overview = self.map_overview();
        // The regular mode's parts bind these; the puzzle modes have none.
        let regular_only = [
            bindings::menu_open_shop(),
            bindings::menu_open_stats(),
            bindings::switch_layers(),
            bindings::copy_wire_value(),
            bindings::create_marker(),
            bindings::export_screenshot(),
        ];
        if self.puzzle.is_some() && regular_only.contains(&key) {
            return;
        }
        match key {
            k if k == bindings::menu_open_shop() => self.hud.open_shop(),
            k if k == bindings::switch_layers() => self.switch_layers(),
            k if k == bindings::copy_wire_value() => self.copy_wire_value(),
            k if k == bindings::menu_open_stats() => {
                self.statistics
                    .show(&self.world, &self.extras, self.realtime);
            }
            k if k == bindings::back() => {
                // The mass selector's handler was added to the top; the
                // blueprint placer's comes before the building placer's, the
                // settings menu's after both.
                if !self.mass.back()
                    && !self.blueprints.abort_placement()
                    && !self.placer.abort_placement(&self.world)
                {
                    self.settings_menu.show(&self.world, self.realtime);
                }
            }
            k if k == bindings::confirm_mass_delete() => {
                let action = self
                    .mass
                    .confirm_delete(&mut self.world, self.prefs.disable_cut_delete_warnings);
                self.mass_action(action);
            }
            k if k == bindings::mass_select_cut() => {
                let action = self.mass.confirm_cut(
                    &mut self.world,
                    self.prefs.disable_cut_delete_warnings,
                    &mut self.blueprints,
                );
                self.mass_action(action);
            }
            k if k == bindings::mass_select_copy() => {
                let action = self.mass.start_copy(&self.world, &mut self.blueprints);
                self.mass_action(action);
            }
            k if k == bindings::paste_last_blueprint() => {
                // `pasteBlueprintRequested`: the mass selector clears its
                // selection, the building placer aborts.
                if self.blueprints.can_paste(self.world.current_layer) {
                    self.mass.clear_selection();
                    self.placer.abort_placement(&self.world);
                }
                self.blueprints
                    .paste(self.world.current_layer, self.placer.current());
            }
            k if k == bindings::mass_select_clear() => self.mass.clear_belts(&mut self.world),
            k if k == bindings::pipette() => {
                // The blueprint placer's abort comes first and stops it.
                if !self.blueprints.abort_placement() {
                    self.placer
                        .pipette(&mut self.world, &self.camera, self.mouse);
                }
            }
            k if k == bindings::rotate_while_placing() => {
                // Bound three times upstream: the blueprint, the building,
                // and the lock side.
                let inverse = self.pressed.contains(&bindings::rotate_inverse_modifier());
                self.blueprints.rotate(inverse);
                self.placer.try_rotate(mods);
                self.placer.switch_direction_lock_side();
            }
            k if k == bindings::cycle_building_variants() => {
                self.placer.cycle_variants(&self.world, mods);
            }
            k if k == bindings::cycle_buildings() => {
                let action = self.hud.cycle_buildings(
                    &self.world,
                    self.placer.current(),
                    mods.rotate_inverse,
                    overview,
                );
                self.apply(action);
            }
            k if k == bindings::center_map() => self.controls.center_on_map(),
            k if k == bindings::create_marker() => {
                self.request_save_marker(self.camera.center, None);
            }
            k if k == bindings::map_zoom_in() => self.controls.zoom_key(&self.camera, true),
            k if k == bindings::map_zoom_out() => self.controls.zoom_key(&self.camera, false),
            k if k == bindings::toggle_hud() => self.hud.ui_hidden = !self.hud.ui_hidden,
            k if k == bindings::toggle_fps_info() => self.debug_info.cycle(),
            k if k == bindings::export_screenshot() => self.dialogs.show_info_with(
                Purpose::ExportScreenshot,
                &t("dialogs.exportScreenshotWarning.title"),
                &t("dialogs.exportScreenshotWarning.desc"),
                &["cancel:good", "ok:bad"],
                self.realtime,
            ),
            k if [
                bindings::rotate_to_up(),
                bindings::rotate_to_down(),
                bindings::rotate_to_right(),
                bindings::rotate_to_left(),
            ]
            .contains(&k) =>
            {
                // `trySetRotate`: the first of the four held, in this order.
                let held = |b: Key| self.pressed.contains(&b);
                let rotation = if held(bindings::rotate_to_up()) {
                    Rotation::R0
                } else if held(bindings::rotate_to_down()) {
                    Rotation::R180
                } else if held(bindings::rotate_to_right()) {
                    Rotation::R90
                } else {
                    Rotation::R270
                };
                self.placer.try_set_rotate(rotation);
            }
            _ => {
                if let Some(building) =
                    hud::building_for_key(&self.world.mode, self.world.current_layer, key)
                {
                    let action = self.hud.select_building(
                        &self.world,
                        building,
                        self.placer.current(),
                        overview,
                    );
                    self.apply(action);
                }
            }
        }
    }

    pub fn key_up(&mut self, key: Key) {
        self.pressed.remove(&key);
        if key == bindings::lock_belt_direction() {
            self.placer.on_direction_lock_released();
        }
    }

    /// Brings Shift, Ctrl and Alt in line with what the window says is
    /// held, as if they were pressed or released now.
    pub fn sync_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool) {
        for (key, down) in [(Key::Shift, shift), (Key::Ctrl, ctrl), (Key::Alt, alt)] {
            match (self.pressed.contains(&key), down) {
                (false, true) => self.key_down(key),
                (true, false) => self.key_up(key),
                _ => {}
            }
        }
    }

    /// The window lost focus: nothing stays held.
    pub fn release_all_keys(&mut self) {
        let lock = self.pressed.contains(&bindings::lock_belt_direction());
        self.pressed.clear();
        if lock {
            self.placer.on_direction_lock_released();
        }
    }

    /// Follows up a mass selector key.
    fn mass_action(&mut self, action: MassAction) {
        let count = |n: usize| format_big_number_full(n as u64);
        match action {
            MassAction::None => {}
            // `buildingsSelectedForBlueprint`: the building placer aborts.
            MassAction::Blueprint { .. } => {
                self.placer.abort_placement(&self.world);
            }
            MassAction::BlueprintsNotUnlocked => self.dialogs.show_info(
                Purpose::Info,
                &T::blueprints_not_unlocked_title(),
                &T::blueprints_not_unlocked_desc(),
                self.realtime,
            ),
            MassAction::ConfirmDelete(n) => self.dialogs.show_warning(
                Purpose::MassDelete,
                &T::mass_delete_confirm_title(),
                &T::mass_delete_confirm_desc().replace("<count>", &count(n)),
                &["cancel:good:escape", "ok:bad:enter"],
                self.realtime,
            ),
            MassAction::ConfirmCut(n) => self.dialogs.show_warning(
                Purpose::MassCut,
                &T::mass_cut_confirm_title(),
                &T::mass_cut_confirm_desc().replace("<count>", &count(n)),
                &["cancel:good:escape", "ok:bad:enter"],
                self.realtime,
            ),
        }
    }

    /// `HUDUnlockNotification.requestClose`: with hints on, level 3 shows
    /// the upgrades and level 5 the keybindings introduction.
    pub fn after_level_closed(&mut self) {
        if !self.hud.offer_hints {
            return;
        }
        match self.world.hub_goals.level {
            3 => self.dialogs.show_info_with(
                Purpose::UpgradesIntroduction,
                &t("dialogs.upgradesIntroduction.title"),
                &t("dialogs.upgradesIntroduction.desc"),
                &["showUpgrades:good:timeout"],
                self.realtime,
            ),
            5 => self.dialogs.show_info_with(
                Purpose::KeybindingsIntroduction,
                &t("dialogs.keybindingsIntroduction.title"),
                &t("dialogs.keybindingsIntroduction.desc"),
                &["showKeybindings:misc", "ok:good:timeout"],
                self.realtime,
            ),
            _ => {}
        }
    }

    /// A dialog was answered: its `ok` (or other button) signal.
    fn on_dialog_answer(&mut self, answer: Answer) {
        match (answer.purpose, answer.button) {
            (Purpose::MassDelete, "ok") => self.mass.do_delete(&mut self.world),
            (Purpose::MassCut, "ok") => {
                let action = self.mass.do_cut(&mut self.world, &mut self.blueprints);
                self.mass_action(action);
            }
            // The entity may be gone (`findByUid`) or no longer a constant
            // signal.
            (Purpose::EditConstantSignal { entity, .. }, "ok" | "valueChosen") => {
                if let Some(signal) = self
                    .world
                    .entities
                    .get_mut(entity)
                    .and_then(|e| e.constant_signal_mut())
                {
                    *signal = answer.item;
                }
            }
            (
                Purpose::EditConstantSignal {
                    entity,
                    delete_on_cancel: true,
                },
                "cancel",
            ) if self
                .world
                .entities
                .get(entity)
                .is_some_and(|e| e.constant_signal().is_some()) =>
            {
                self.world.try_delete_building(entity);
            }
            (Purpose::CreateMarker, "ok") => {
                let label = self.dialogs.answered_text.take().unwrap_or_default();
                waypoints::add(
                    &mut self.extras.waypoints,
                    label,
                    self.marker_center,
                    self.camera.zoom,
                    self.world.current_layer,
                );
                self.hud.notify(
                    t("ingame.waypoints.creationSuccessNotification"),
                    NotificationKind::Success,
                    self.realtime,
                );
            }
            (Purpose::EditMarker(i), "ok") => {
                let label = self.dialogs.answered_text.take().unwrap_or_default();
                waypoints::rename(&mut self.extras.waypoints, i, label);
                self.hud.notify(
                    t("ingame.waypoints.creationSuccessNotification"),
                    NotificationKind::Success,
                    self.realtime,
                );
            }
            (Purpose::ExportScreenshot, "ok") => {
                self.export = Some(screenshot::build(
                    &self.scene,
                    &self.world,
                    &mut self.assets,
                    self.realtime,
                ));
            }
            (Purpose::UpgradesIntroduction, "showUpgrades") => self.hud.open_shop(),
            (Purpose::KeybindingsIntroduction, "showKeybindings") => {
                self.request = Some(StateRequest::Keybindings);
            }
            (Purpose::ReportPuzzle, "optionSelected") => {
                let reason = ["profane", "unsolvable", "trolling"][answer.option.unwrap_or(0)];
                if let Some(id) = self
                    .puzzle
                    .as_ref()
                    .and_then(|p| p.meta.as_ref())
                    .map(|m| m.id)
                {
                    self.dialogs.show_loading("", self.realtime);
                    self.api = Some((ApiOp::Report, api::report_puzzle(id, reason)));
                }
            }
            (Purpose::SubmitPuzzle, "ok") => {
                let short_key = self.dialogs.answered_text.take().unwrap_or_default();
                let title = self.dialogs.answered_before.take().unwrap_or_default();
                self.submit_puzzle(title.trim().to_string(), short_key.trim().to_string());
            }
            (Purpose::PuzzleSubmitOk, "ok") => {
                self.request = Some(StateRequest::PuzzleMenu {
                    continue_queue: false,
                });
            }
            (Purpose::PuzzleSubmitError, "retry") => {
                let (title, short_key) = std::mem::take(&mut self.submit_retry);
                self.start_puzzle_submit(title, short_key);
            }
            (Purpose::EditMarker(i), "delete") if i < self.extras.waypoints.len() => {
                self.extras.waypoints.remove(i);
            }
            _ => {}
        }
    }

    /// Whether something covers the game (`isBlockingOverlay`).
    fn blocking_overlay(&self) -> bool {
        self.dialogs.is_open()
            || self.settings_menu.visible
            || self.statistics.is_blocking()
            || self.hud.blocking_overlay_open()
            || self.puzzle.as_ref().is_some_and(PuzzleHud::blocking)
    }

    /// A click on a settings menu button.
    fn on_menu_button(&mut self, button: MenuButton) {
        match button {
            MenuButton::Continue => self.settings_menu.close(),
            MenuButton::Settings => self.request = Some(StateRequest::Settings),
            // `goBackToMenu()`: a puzzle goes back to the puzzle menu.
            MenuButton::Menu if self.puzzle.is_some() => {
                self.request = Some(StateRequest::PuzzleMenu {
                    continue_queue: false,
                })
            }
            MenuButton::Menu => self.request = Some(StateRequest::Menu),
        }
    }

    // ---- mouse -----------------------------------------------------------

    pub fn mouse_down(&mut self, pos: [f32; 2], button: MouseButton) {
        self.mouse = Some(pos);
        let mods = self.mods();
        let overview = self.map_overview();
        let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
        // A dialog covers the screen.
        if self.dialogs.mouse_down(&canvas, pos, self.realtime)
            || self.settings_menu.mouse_down(&canvas, pos)
            || self.statistics.mouse_down(&canvas, pos)
        {
            return;
        }
        if let Some(p) = &mut self.puzzle
            && !self.hud.ui_hidden | p.blocking()
            && p.mouse_down(&canvas, &self.world, pos)
        {
            return;
        }
        if self.hud.mouse_down(
            &canvas,
            pos,
            &self.world,
            &self.extras,
            overview,
            self.realtime,
        ) {
            return;
        }
        if self.hud.blocking_overlay_open() {
            return;
        }
        let regular = self.puzzle.is_none();
        let editor = self.world.mode.is_editor();
        let taken = self
            .blueprints
            .mouse_down(&mut self.world, &self.camera, pos, button)
            || self
                .placer
                .mouse_down(&mut self.world, &self.camera, pos, button, mods)
            || self.mass.mouse_down(
                &self.camera,
                pos,
                button,
                self.pressed.contains(&bindings::mass_select_start()),
                self.pressed
                    .contains(&bindings::mass_select_select_multiple()),
            )
            || (regular && self.waypoint_mouse_down(pos, button))
            || (regular && self.lever_toggle(pos, button))
            || ((regular || editor) && self.edit_constant_signal_at(pos, button));
        self.on_manually_placed();
        if !taken && button == MouseButton::Left {
            self.controls.start_drag(pos);
        }
    }

    /// Two fingers down: the map pinches instead of moving.
    pub fn start_pinch(&mut self, touches: [[f32; 2]; 2]) {
        self.controls.start_pinch(touches);
    }

    /// Two fingers moving: pinch zoom and pan.
    pub fn pinch(&mut self, touches: [[f32; 2]; 2]) {
        self.controls.pinch(&mut self.camera, touches);
    }

    pub fn mouse_move(&mut self, pos: [f32; 2]) {
        self.mouse = Some(pos);
        if self.dialogs.is_open() {
            let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
            self.dialogs.mouse_move(&canvas, pos, self.realtime);
        }
        if self.statistics.visible && !self.dialogs.is_open() {
            let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
            self.statistics.mouse_move(&canvas, pos);
        }
        {
            let overview = self.map_overview();
            let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
            self.settings_menu.mouse_move(&canvas, pos);
            if let Some(p) = &mut self.puzzle {
                p.mouse_move(&canvas, &self.world, pos);
            }
            self.hud.mouse_move(
                &canvas,
                pos,
                &self.world,
                &self.extras,
                overview,
                self.realtime,
            );
        }
        if self.blocking_overlay() {
            return;
        }
        // The blueprint placer's move handler comes first and, holding a
        // blueprint, stops the rest (the map doesn't pan).
        if self.blueprints.mouse_move() {
            return;
        }
        self.mass.mouse_move(pos);
        let mods = self.mods();
        let animating = self.camera_animating();
        let taken = self
            .placer
            .mouse_move(&mut self.world, &self.camera, pos, mods, animating);
        self.on_manually_placed();
        if !taken {
            self.controls.drag(&mut self.camera, pos);
        }
    }

    pub fn mouse_up(&mut self, pos: [f32; 2], _button: MouseButton) {
        self.mouse = Some(pos);
        let mods = self.mods();
        let overview = self.map_overview();
        let current = self.placer.current();
        let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
        if self.dialogs.is_open() {
            let answer = self.dialogs.mouse_up(&canvas, pos, self.realtime);
            self.controls.stop_drag();
            if let Some(answer) = answer {
                self.on_dialog_answer(answer);
            }
            // The camera's up handlers listen on the window, under the
            // dialog too.
            self.placer
                .mouse_up(&mut self.world, &self.camera, self.mouse, mods);
            self.mass.mouse_up(&self.world, &self.camera);
            self.on_manually_placed();
            return;
        }
        if self.settings_menu.visible {
            let button = self.settings_menu.mouse_up(&canvas, pos);
            self.controls.stop_drag();
            if let Some(button) = button {
                self.on_menu_button(button);
            }
            return;
        }
        if self.statistics.visible {
            self.statistics
                .mouse_up(&canvas, pos, &self.world, &self.extras, self.realtime);
            self.controls.stop_drag();
            return;
        }
        let puzzle_action = self
            .puzzle
            .as_mut()
            .and_then(|p| p.mouse_up(&canvas, &self.world, pos, self.realtime));
        let action = self.hud.mouse_up(
            &canvas,
            pos,
            &mut self.world,
            &mut self.extras,
            current,
            overview,
            self.realtime,
        );
        self.controls.stop_drag();
        self.placer
            .mouse_up(&mut self.world, &self.camera, self.mouse, mods);
        // An up post-handler.
        self.mass.mouse_up(&self.world, &self.camera);
        self.on_manually_placed();
        self.apply(action);
        if let Some(a) = puzzle_action {
            self.on_puzzle_action(a);
        }
    }

    /// A click on one of the puzzle HUD's parts.
    pub fn on_puzzle_action(&mut self, action: PuzzleAction) {
        match action {
            PuzzleAction::BackToMenu => {
                self.request = Some(StateRequest::PuzzleMenu {
                    continue_queue: false,
                });
            }
            PuzzleAction::ModifyZone(dw, dh) => {
                if self.world.modify_zone(dw, dh)
                    == shapez_sim::puzzle::ZoneChange::BuildingsOutside
                {
                    self.dialogs.show_warning(
                        Purpose::Info,
                        &t("dialogs.puzzleResizeBadBuildings.title"),
                        &t("dialogs.puzzleResizeBadBuildings.desc"),
                        &["ok:good"],
                        self.realtime,
                    );
                }
                self.refresh_camera_limits();
            }
            PuzzleAction::Trim => {
                self.world.trim_zone();
                self.refresh_camera_limits();
            }
            PuzzleAction::ClearItems => self.world.clear_all_belts_and_items(),
            PuzzleAction::ResetPuzzle => self.world.reset_puzzle(),
            PuzzleAction::NextPuzzle => {
                self.request = Some(StateRequest::PuzzleMenu {
                    continue_queue: true,
                });
            }
            PuzzleAction::Completed { liked, time, then } => {
                // `trackCompleted(liked, time)` behind a loading dialog;
                // its errors are ignored.
                let Some(id) = self
                    .puzzle
                    .as_ref()
                    .and_then(|p| p.meta.as_ref())
                    .map(|m| m.id)
                else {
                    return;
                };
                self.dialogs.show_loading("", self.realtime);
                self.api = Some((ApiOp::Complete(then), api::complete_puzzle(id, time, liked)));
            }
            PuzzleAction::Review | PuzzleAction::Share | PuzzleAction::Report => {
                self.on_puzzle_dialog_action(action);
            }
        }
    }

    /// The puzzle parts that open dialogs: the editor's review, the
    /// player's share and report.
    fn on_puzzle_dialog_action(&mut self, action: PuzzleAction) {
        let meta = self.puzzle.as_ref().and_then(|p| p.meta.clone());
        match action {
            PuzzleAction::Share => {
                // `share()`: copies the short key and says so.
                let Some(meta) = meta else { return };
                self.copy_text(meta.short_key.clone());
                self.dialogs.show_info(
                    Purpose::Info,
                    &t("dialogs.puzzleShare.title"),
                    &t("dialogs.puzzleShare.desc").replace("<key>", &meta.short_key),
                    self.realtime,
                );
            }
            PuzzleAction::Report => {
                // `reportPuzzle()`.
                let options = ["profane", "unsolvable", "trolling"]
                    .iter()
                    .map(|o| t(&format!("dialogs.puzzleReport.options.{o}")))
                    .collect();
                self.dialogs.show_option_chooser(
                    Purpose::ReportPuzzle,
                    &t("dialogs.puzzleReport.title"),
                    options,
                    None,
                    self.realtime,
                );
            }
            PuzzleAction::Review => self.start_puzzle_review(),
            _ => {}
        }
    }

    /// `HUDPuzzleEditorReview.startReview()`: a problem shows at once;
    /// otherwise 750 ms behind a loading dialog the review simulates.
    fn start_puzzle_review(&mut self) {
        if let Some(error) = self.world.validate_puzzle() {
            self.dialogs.show_warning(
                Purpose::Info,
                &t("puzzleMenu.validation.title"),
                &t(&format!("puzzleMenu.validation.{error}")),
                &["ok:good"],
                self.realtime,
            );
            return;
        }
        self.dialogs
            .show_loading(&t("puzzleMenu.validatingPuzzle"), self.realtime);
        self.review_at = Some(self.realtime + 0.75);
    }

    /// The review's timeout: the belts and items are cleared, then up to 30
    /// seconds of ticks run until the puzzle validates (checked every 100
    /// ticks). Too quick a solve, or none, is refused; else the submit
    /// form opens.
    fn run_puzzle_review(&mut self) {
        self.world.clear_all_belts_and_items();
        let max_ticks = (self.world.tickrate.current_tick_rate * 30.0).round() as u32;
        let mut simulated = 0u32;
        while simulated < max_ticks {
            self.world.tick();
            simulated += 1;
            if simulated.is_multiple_of(100) && self.world.validate_puzzle().is_none() {
                break;
            }
        }
        self.dialogs.close_loading();
        if simulated <= 500 {
            self.dialogs.show_warning(
                Purpose::Info,
                &t("puzzleMenu.validation.title"),
                &t("puzzleMenu.validation.autoComplete"),
                &["ok:good"],
                self.realtime,
            );
            return;
        }
        if let Some(error) = self.world.validate_puzzle()
            && simulated == max_ticks
        {
            self.dialogs.show_warning(
                Purpose::Info,
                &t("puzzleMenu.validation.title"),
                &t(&format!("puzzleMenu.validation.{error}")),
                &["ok:good"],
                self.realtime,
            );
            return;
        }
        self.start_puzzle_submit(String::new(), String::new());
    }

    /// `startSubmit(title, shortKey)`: the name, an icon picked from the
    /// goals' shapes (and random freeplay ones up to 8) and its short key.
    fn start_puzzle_submit(&mut self, title: String, short_key: String) {
        use shapez_sim::item::Item;
        let mut items: Vec<Item> = Vec::new();
        for goal in self
            .world
            .entities
            .iter()
            .filter_map(|e| e.goal_acceptor().as_ref())
        {
            if let Some(item @ Item::Shape(_)) = goal.item
                && !items.iter().any(|i| i.equals(&item))
            {
                items.push(item);
            }
        }
        while items.len() < 8 {
            let level = (10.0 + math_random() * 10000.0).round() as u64;
            let shape = self
                .world
                .hub_goals
                .compute_freeplay_shape(level, self.world.map.seed);
            items.push(Item::Shape(shape));
        }
        let mut form = Form::new(
            items,
            "",
            Some(constant_signal::SHAPE_VIEWER_URL),
            &short_key,
            Validator::ShortKey,
            self.realtime,
        );
        form.placeholder = "CuCuCuCu".into();
        form.choose_fills_input = true;
        form.items_label = t("dialogs.submitPuzzle.descIcon");
        form.before = Some(crate::dialogs::FormInput {
            label: t("dialogs.submitPuzzle.descName"),
            input: crate::dialogs::TextInput::new(&title, self.realtime),
            validator: Validator::PuzzleName,
            placeholder: t("dialogs.submitPuzzle.placeholderName"),
        });
        self.dialogs.show_form(
            Purpose::SubmitPuzzle,
            &t("dialogs.submitPuzzle.title"),
            "<br>",
            form,
            &["ok:good:enter"],
            true,
            self.realtime,
        );
    }

    /// The submit form's `ok`: `doSubmitPuzzle(title.trim(), shortKey.trim())`.
    fn submit_puzzle(&mut self, title: String, short_key: String) {
        let data = shapez_sim::puzzle::PuzzleGame::from_world(&self.world).to_value();
        self.dialogs
            .show_loading(&t("puzzleMenu.submittingPuzzle"), self.realtime);
        let pending = api::submit_puzzle(&title, &short_key, &data);
        self.api = Some((ApiOp::Submit { title, short_key }, pending));
    }

    /// A settled puzzle API call.
    fn on_api_result(&mut self, op: ApiOp, result: Result<shapez_sim::save::Value, String>) {
        self.dialogs.close_loading();
        match (op, result) {
            (ApiOp::Submit { .. }, Ok(_)) => self.dialogs.show_info(
                Purpose::PuzzleSubmitOk,
                &t("dialogs.puzzleSubmitOk.title"),
                &t("dialogs.puzzleSubmitOk.desc"),
                self.realtime,
            ),
            (ApiOp::Submit { title, short_key }, Err(err)) => {
                self.submit_retry = (title, short_key);
                self.dialogs.show_warning(
                    Purpose::PuzzleSubmitError,
                    &t("dialogs.puzzleSubmitError.title"),
                    &format!("{} {err}", t("dialogs.puzzleSubmitError.desc")),
                    &["cancel", "retry:good"],
                    self.realtime,
                );
            }
            (ApiOp::Report, Ok(_)) => self.dialogs.show_info(
                Purpose::Info,
                &t("dialogs.puzzleReportComplete.title"),
                &t("dialogs.puzzleReportComplete.desc"),
                self.realtime,
            ),
            (ApiOp::Report, Err(err)) => self.dialogs.show_info(
                Purpose::Info,
                &t("dialogs.puzzleReportError.title"),
                &format!("{} {err}", t("dialogs.puzzleReportError.desc")),
                self.realtime,
            ),
            (ApiOp::Complete(then), _) => match then {
                AfterCompletion::KeepPlaying => {
                    if let Some(p) = &mut self.puzzle {
                        p.completion = None;
                    }
                }
                AfterCompletion::Menu => {
                    self.request = Some(StateRequest::PuzzleMenu {
                        continue_queue: false,
                    });
                }
                AfterCompletion::NextPuzzle => {
                    self.request = Some(StateRequest::PuzzleMenu {
                        continue_queue: true,
                    });
                }
            },
        }
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
    }

    /// The wheel (`deltaY`, browser sign): scrolls the statistics, or zooms
    /// in for `deltaY < 0`.
    pub fn wheel(&mut self, delta_y: f64) {
        if self.statistics.visible && !self.dialogs.is_open() {
            let canvas = Canvas::new(&mut self.scratch, &mut self.assets, self.camera, self.dpr);
            self.statistics.wheel(&canvas, self.mouse, delta_y);
            return;
        }
        if self.blocking_overlay() {
            return;
        }
        self.controls
            .wheel(&mut self.camera, delta_y < 0.0, self.mouse);
    }

    // ---- frames ----------------------------------------------------------

    /// Advances the game by `dt_ms` of real time.
    pub fn frame(&mut self, dt_ms: f64) {
        let dt_ms = dt_ms.clamp(0.0, 1000.0);
        self.realtime += dt_ms / 1000.0;
        audio::set_clock(self.realtime);
        // The settings menu pauses the game (`shouldPauseGame`) and the
        // canvas (`shouldPauseRendering`).
        let paused = self.settings_menu.visible;
        if !paused {
            self.world.map_overview_active = self.map_overview();
            let meter = &mut self.meter;
            self.world.advance_with(dt_ms, |world| {
                let started = meter.begin_tick(world.tickrate.current_tick_rate);
                world.update_logic();
                meter.end_tick(started);
            });
        }
        if self.review_at.is_some_and(|at| self.realtime >= at) {
            self.review_at = None;
            self.run_puzzle_review();
        }
        if let Some(result) = self.api.as_ref().and_then(|(_, p)| p.poll()) {
            let (op, _) = self.api.take().expect("polled");
            self.on_api_result(op, result);
        }
        self.paused_render = match (paused, self.paused_render) {
            (true, None) => Some(self.realtime),
            (true, at) => at,
            (false, _) => None,
        };

        let overlay = self.blocking_overlay();
        let held = |k| !overlay && self.pressed.contains(&k);
        let keys = MoveKeys {
            up: held(bindings::map_move_up()),
            down: held(bindings::map_move_down()),
            left: held(bindings::map_move_left()),
            right: held(bindings::map_move_right()),
            faster: held(bindings::map_move_faster()),
        };
        let edge_pan = self.focused && !overlay;
        self.controls
            .update(&mut self.camera, dt_ms as f32, keys, self.mouse, edge_pan);

        let mods = self.mods();
        let animating = self.camera_animating();
        self.placer.update(
            &mut self.world,
            &self.camera,
            self.mouse,
            mods,
            animating,
            overlay,
        );
        self.on_manually_placed();
        self.hud
            .on_selection_changed(&self.world.mode, self.placer.current());
        self.mass.on_building_selected(self.placer.current());
        self.blueprints.on_building_selected(self.placer.current());
        self.mass.prune(&self.world);
        self.hud.update(&self.world, self.realtime);
        // `signals.puzzleComplete`: the player's completion screen.
        if self.world.take_puzzle_complete()
            && !self.world.mode.is_editor()
            && let Some(p) = &mut self.puzzle
        {
            p.show_completion(self.world.time.now(), self.realtime);
        }
        self.statistics.update(&self.world, &self.extras);
        let mouse = self.mouse.unwrap_or([0.0, 0.0]);
        let tile = |(x, y): (f32, f32)| ((x / 32.0).floor() as i32, (y / 32.0).floor() as i32);
        self.debug_info.update(
            &self.meter,
            self.world.tickrate.current_tick_rate,
            self.realtime,
            tile(self.camera.screen_to_world(mouse[0], mouse[1])),
            tile((self.camera.center[0], self.camera.center[1])),
        );

        if let Some(sg) = &self.savegame {
            sg.store.work(SAVE_WORK_PER_FRAME);
        }
        if self.savegame.is_some()
            && let Some(interval) = self.prefs.autosave_seconds
            && self.realtime - self.last_save >= interval
            && let Err(e) = self.save()
        {
            eprintln!("autosave failed: {e}");
            self.last_save = self.realtime;
        }
        self.scene.prepare(&mut self.world, &self.camera);
    }

    /// Builds this frame's draw list.
    pub fn draw(&mut self) -> &DrawList {
        self.list.clear();
        self.assets.begin_frame();
        self.meter.on_frame_rendered();
        let mods = self.mods();
        let overview = self.map_overview();
        let mut canvas = Canvas::new(&mut self.list, &mut self.assets, self.camera, self.dpr);
        let canvas_time = self.paused_render.unwrap_or(self.realtime);
        self.scene.mouse_tile = self.mouse.map(|m| self.camera.screen_to_tile(m[0], m[1]));
        self.scene.draw(&mut canvas, &self.world, canvas_time);
        // `partsOrder`: the mass selector draws before the placer.
        self.mass.draw(&mut canvas, &self.world, &self.camera);
        self.placer
            .draw(&mut canvas, &self.world, self.mouse, mods, canvas_time);
        // The placer ends with `drawLayerPeek` for buildings that show it.
        if !overview
            && self
                .placer
                .current()
                .is_some_and(layer_preview::shows_preview)
        {
            layer_preview::draw(
                &mut canvas,
                &self.world,
                &self.camera,
                &self.scene.settings.theme,
                self.mouse,
            );
        }
        self.blueprints.draw(&mut canvas, &self.world, self.mouse);
        // `colorBlindHelper` draws after the placers.
        let color_below = if self.prefs.color_blind_helper {
            self.scene.mouse_tile.and_then(|tile| {
                color_blind::color_below(&self.world, tile, self.world.current_layer)
                    .map(|c| (tile, c))
            })
        } else {
            None
        };
        if let Some((tile, _)) = color_below {
            color_blind::draw_tile(&mut canvas, tile, self.hud.dark);
        }
        let regular = self.puzzle.is_none();
        // `minerHighlight`, between the color helper and the tooltip.
        if regular {
            miner_highlight::draw(
                &mut canvas,
                &self.world,
                &self.camera,
                self.mouse,
                overview,
                hud::effective_ui_scale(self.camera.viewport),
            );
        }
        // `shapeTooltip`: not while placing or selecting.
        let tooltip = (self.prefs.shape_tooltip_always_on
            || self.pressed.contains(&bindings::show_shape_tooltip()))
            && self.placer.current().is_none()
            && !self.mass.is_dragging()
            && self.mass.selected.is_empty()
            && self.blueprints.current().is_none();
        if tooltip
            && let Some(id) = self
                .scene
                .mouse_tile
                .and_then(|t| shape_tooltip::entity_at(&self.world, t, self.world.current_layer))
        {
            shape_tooltip::draw(&mut canvas, &self.world, &self.camera, id);
        }
        // `interactiveTutorial` (only with hints on) draws last on the map.
        if regular {
            tutorial_overlay::draw(
                &mut canvas,
                &self.world,
                shapez_sim::tutorial::current_hint(&self.world).filter(|_| self.hud.offer_hints),
                self.placer.current(),
                self.world.time.now(),
                self.realtime,
                self.hud.dark,
            );
            // `hud.drawOverlays`: screen space, under the HUD's DOM parts, in
            // the parts' order (waypoints before wire info).
            self.markers
                .draw(&mut canvas, &self.extras.waypoints, self.mouse, overview);
            wire_info::draw(
                &mut canvas,
                &self.world,
                &self.camera,
                &self.scene.settings.theme,
                self.mouse,
                overview,
            );
        }
        self.hud.draw(
            &mut canvas,
            &self.world,
            &self.extras,
            Placing {
                current: self.placer.current(),
                belt_planner: self.placer.is_direction_lock_active(mods),
                always_multiplace: self.placer.settings.always_multiplace,
                anything_selected: !self.mass.selected.is_empty(),
                blueprint_active: self.blueprints.current().is_some(),
                last_blueprint: self.blueprints.last_available(),
                blueprint_cost: self.blueprints.cost_display(&self.world),
                variant: self.placer.variant,
            },
            // The dialog's overlay takes the pointer.
            self.mouse.filter(|_| {
                !self.dialogs.is_open() && !self.settings_menu.visible && !self.statistics.visible
            }),
            overview,
            self.realtime,
        );
        if let Some(p) = &mut self.puzzle {
            p.dark = self.hud.dark;
            p.draw(
                &mut canvas,
                &self.world,
                self.mouse
                    .filter(|_| !self.dialogs.is_open() && !self.settings_menu.visible),
                self.hud.ui_hidden,
                self.realtime,
            );
        }
        let ui = hud::Ui::new(canvas.camera.viewport);
        if !self.hud.ui_hidden {
            if regular && overview && self.hud.offer_hints {
                waypoints::draw_hint(&mut canvas, &ui, &bindings::create_marker().label());
            }
            if let Some((_, color)) = color_below {
                color_blind::draw_label(&mut canvas, color, self.hud.dark);
            }
            self.debug_info
                .draw(&mut canvas, &ui, &crate::debug_info::version());
        }
        self.statistics.draw(
            &mut canvas,
            &self.world,
            &self.extras,
            self.mouse
                .filter(|_| !self.dialogs.is_open() && !self.settings_menu.visible),
            self.realtime,
        );
        self.settings_menu.draw(
            &mut canvas,
            self.mouse.filter(|_| !self.dialogs.is_open()),
            self.realtime,
        );
        self.dialogs.draw(&mut canvas, self.mouse, self.realtime);
        &self.list
    }
}

/// Text for a dialog, which reads `<br>` and other markup (and no
/// entities): angle brackets from a savegame are left out.
fn plain_text(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '<' | '>')).collect()
}
