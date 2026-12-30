//! The app's states (`core/state_manager.js`): the main menu, the settings
//! and the game, and the fade between them. Upstream fades the page out over
//! 0.2 s, swaps the state and fades the new one in over 0.2 s (`body` opacity
//! over the `#dee1ea` page background, `ease-out`); a game has no fade in. A
//! save the menu opens is loaded while the menu fades out.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use shapez_render::assets::Assets;
use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{DrawList, Rect, Rgba};
use shapez_render::translations;
use shapez_save::store::{Loaded, SaveStore, StoreError};
use shapez_save::{AppSettings, SettingValue};

use crate::game::{Game, PuzzleCreation, Savegame, StateRequest, TICK_RATE};
use crate::hud::{S, set_ui_scale};
use crate::input::{Key, MouseButton};
use crate::main_menu::{MainMenu, MenuAction};
use crate::puzzle_menu::{LoginAction, LoginScreen, PuzzleMenuAction, PuzzleMenuScreen};
use crate::settings_screen::{SettingsAction, SettingsScreen};
use crate::textual::{Page, TextualAction, TextualScreen};

/// `$mainBgColor`, what shows while a state fades (`html`'s background).
const PAGE_BG: Rgba = Rgba::hex(0xdee1ea);
/// `$darkModeGameBackground`: `html`'s background in the dark theme
/// (`html[data-theme="dark"]`), so a fade there goes dark, not light.
const DARK_PAGE_BG: Rgba = Rgba::hex(0x535866);
/// Each half of a state change, in seconds.
const FADE_SECONDS: f64 = 0.2;

/// The state the app is in.
pub enum Screen {
    Menu(Box<MainMenu>),
    Settings(Box<SettingsScreen>),
    /// The keybindings, mods or about state.
    Textual(Box<TextualScreen>),
    Game(Box<Game>),
    /// `LoginState`: the puzzle API's token, on the way to the puzzle
    /// menu.
    Login(Box<LoginScreen>),
    /// `PuzzleMenuState`.
    PuzzleMenu(Box<PuzzleMenuScreen>),
    /// Only while one state is swapped for the next.
    Empty,
}

/// Where a finger is in its touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Started,
    Moved,
    /// Lifted or cancelled.
    Ended,
}

/// What the app should do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellRequest {
    /// Close the window.
    Exit,
    /// Open a link in the browser.
    OpenUrl(String),
    /// The `fullscreen` setting: go fullscreen or back to a window.
    Fullscreen(bool),
    /// `storage.requestOpenFile("bin")` for the menu's import: the answer
    /// goes to `Shell::import_savegame`.
    OpenSavegameFile,
    /// `storage.requestSaveFile(filename, contents)`: a "save file" dialog
    /// that writes `bytes` where the player picks.
    SaveFile { filename: String, bytes: Vec<u8> },
}

/// A state change on its way.
enum Change {
    NewGame,
    Resume(String),
    Menu,
    /// `goToSettings` from the menu or the game.
    Settings,
    /// The settings screen's back button.
    Back,
    /// A textual state, from the settings or (the mods) from the menu.
    Open(Page),
    /// A textual state's back button.
    TextualBack,
    /// `performRestart`: the app starts over (on the main menu) in the
    /// language the settings now hold.
    Restart,
    /// The main menu's puzzle button: `LoginState`.
    Login,
    /// `PuzzleMenuState` with its payload: the queue to continue and an
    /// error to show.
    PuzzleMenu {
        queue: Vec<i64>,
        error: Option<(String, String)>,
    },
    /// `InGameState` with a puzzle mode.
    Puzzle(PuzzleCreation),
}

/// A settings page floating over the running game: the pause menu's
/// settings button (and the pages it opens), and the level 5 dialog's
/// keybindings. The game keeps running and showing underneath, so nothing
/// is saved and reloaded on the way (upstream leaves the game for a state
/// of its own).
enum Overlay {
    Settings(Box<SettingsScreen>),
    /// A textual page; `from_settings`: its back returns to the settings
    /// (else it closes).
    Textual {
        screen: Box<TextualScreen>,
        from_settings: bool,
    },
}

/// What an overlay page asked for.
enum OverlayAction {
    Settings(Option<SettingsAction>),
    Textual(Option<TextualAction>),
}

/// Where a textual state goes back to.
enum TextualBack {
    /// `moveToStateAddGoBack` from the settings.
    Settings,
    /// The mods from the main menu (`backToStateId: MainMenuState`).
    Menu(SaveStore),
    /// The keybindings from the game's level 5 dialog (`goToKeybindings`:
    /// back reloads the game).
    Game(SaveStore, String),
}

/// Where the settings screen goes back to, with what the state it left
/// handed over.
enum ReturnTo {
    Menu(SaveStore),
    /// The game, reloaded from its savegame (`backToStateId: InGameState`
    /// with `loadSavegame`).
    Game(SaveStore, String),
    /// A puzzle game, started again from its creation payload (puzzle
    /// games aren't saved).
    Puzzle(PuzzleCreation),
}

/// A savegame being loaded on a thread of its own while the menu fades
/// out, so that the game is ready when the fade is over.
struct Opening(JoinHandle<Result<Loaded, StoreError>>);

impl Opening {
    /// `None` where threads can't be made (the browser): the save is then
    /// loaded once the fade is over.
    fn start(store: &Arc<SaveStore>, id: &str) -> Option<Opening> {
        let (store, id) = (store.clone(), id.to_string());
        std::thread::Builder::new()
            .name("shapez-open".into())
            .spawn(move || store.load(&id, TICK_RATE))
            .ok()
            .map(Opening)
    }

    /// What the savegame loaded as, waiting for it if it isn't ready;
    /// `None` if the thread died.
    fn finish(self) -> Option<Result<Loaded, StoreError>> {
        self.0.join().ok()
    }
}

pub struct Shell {
    pub screen: Screen,
    /// The savegames folder.
    dir: PathBuf,
    /// The assets while the menu shows (the game owns them while it runs).
    assets: Option<Assets>,
    pub list: DrawList,
    scratch: DrawList,
    camera: Camera,
    pub dpr: f32,
    pub mouse: Option<[f32; 2]>,
    /// Where a controller put the pointer, when the system's cursor
    /// couldn't be moved there (Wayland): drawn by the game instead.
    pub pad_pointer: Option<[f32; 2]>,
    /// The fingers on the screen, oldest first (`event.touches`).
    touches: Vec<(u64, [f32; 2])>,
    /// `clickDetectorGlobals.lastTouchTime`, in seconds.
    last_touch: Option<f64>,
    pub focused: bool,
    /// Real time since the app started, in seconds.
    realtime: f64,
    /// A change fading out: what, and when it started.
    leaving: Option<(Change, f64)>,
    /// The save a menu fading out will open.
    opening: Option<Opening>,
    /// When the current state started fading in.
    entered_at: f64,
    pub requests: Vec<ShellRequest>,
    seed: i64,
    /// The app settings (`app_settings.bin` in the savegames folder).
    pub settings: AppSettings,
    /// Where the settings screen returns to, while it shows.
    return_to: Option<ReturnTo>,
    /// Where the textual state returns to, while it shows.
    textual_back: Option<TextualBack>,
    /// A page floating over the game, and when it opened (its fade-in).
    overlay: Option<(Overlay, f64)>,
    /// Whether the pause menu was open under the overlay (it comes back
    /// when the overlay closes).
    overlay_over_pause: bool,
    /// Whether the language's strings are still being fetched (the browser
    /// build).
    language_wanted: bool,
}

/// The system's preferred language, as a `LANGUAGES` id.
fn system_language() -> &'static str {
    let locales: Vec<String> = sys_locale::get_locales().collect();
    translations::detect_language(&locales)
}

/// The language the game in `dir` will start in, as a `LANGUAGES` id: the
/// browser build fetches its strings first.
pub fn starting_language(dir: &std::path::Path) -> String {
    match AppSettings::load(dir).enum_id("language") {
        "auto-detect" => system_language().to_string(),
        id => id.to_string(),
    }
}

impl Shell {
    /// When the current screen was entered: changes with every game opened
    /// or left.
    pub fn entered_at(&self) -> f64 {
        self.entered_at
    }

    /// Opens on the main menu with the savegames in `dir`.
    pub fn menu(
        dir: PathBuf,
        assets: Assets,
        viewport: [f32; 2],
        dpr: f32,
        seed: i64,
    ) -> Result<Shell, String> {
        let store = SaveStore::open(dir.clone()).map_err(|e| e.to_string())?;
        let mut shell = Shell::bare(dir, Some(assets), viewport, dpr, seed);
        let mut menu = MainMenu::new(store, 0.0);
        menu.set_dark(shell.settings.enum_id("theme") == "dark");
        menu.language = shell.settings.enum_id("language").to_string();
        shell.screen = Screen::Menu(Box::new(menu));
        Ok(shell)
    }

    /// Opens straight into `game`.
    pub fn game(dir: PathBuf, game: Game, seed: i64) -> Shell {
        let (viewport, dpr) = (game.camera.viewport, game.dpr);
        let mut shell = Shell::bare(dir, None, viewport, dpr, seed);
        let mut game = game;
        game.apply_settings(&shell.settings);
        shell.screen = Screen::Game(Box::new(game));
        shell
    }

    fn bare(
        dir: PathBuf,
        assets: Option<Assets>,
        viewport: [f32; 2],
        dpr: f32,
        seed: i64,
    ) -> Shell {
        // `ApplicationSettings.initialize`: the stored settings, applied.
        let settings = AppSettings::load(&dir);
        crate::input::keymap::set_overrides(&settings.keybinding_overrides);
        set_ui_scale(settings.ui_scale() as f32);
        // A page may only go fullscreen on a click, so the web build waits
        // for the setting to be switched.
        let requests = if cfg!(target_arch = "wasm32") {
            Vec::new()
        } else {
            vec![ShellRequest::Fullscreen(settings.bool("fullscreen"))]
        };
        Shell {
            screen: Screen::Empty,
            dir,
            assets,
            list: DrawList::default(),
            scratch: DrawList::default(),
            camera: Camera::new(viewport),
            dpr,
            mouse: None,
            pad_pointer: None,
            touches: Vec::new(),
            last_touch: None,
            focused: true,
            realtime: 0.0,
            leaving: None,
            opening: None,
            // The first screen is just there: CE's fades in over its
            // loading screen, which this game hasn't got (or, in the
            // browser, the page's own, under the canvas).
            entered_at: -FADE_SECONDS,
            requests,
            seed,
            settings,
            return_to: None,
            textual_back: None,
            overlay: None,
            overlay_over_pause: false,
            language_wanted: false,
        }
    }

    pub fn camera(&self) -> Camera {
        match &self.screen {
            Screen::Game(g) => g.camera,
            Screen::Menu(_)
            | Screen::Settings(_)
            | Screen::Textual(_)
            | Screen::Login(_)
            | Screen::PuzzleMenu(_)
            | Screen::Empty => self.camera,
        }
    }

    pub fn assets_mut(&mut self) -> &mut Assets {
        match &mut self.screen {
            Screen::Game(g) => &mut g.assets,
            Screen::Menu(_)
            | Screen::Settings(_)
            | Screen::Textual(_)
            | Screen::Login(_)
            | Screen::PuzzleMenu(_)
            | Screen::Empty => self.assets.as_mut().expect("the menu holds the assets"),
        }
    }

    /// A base screenshot the game asked for (F3), to render and save.
    pub fn take_export(&mut self) -> Option<crate::screenshot::Export> {
        match &mut self.screen {
            Screen::Game(g) => g.export.take(),
            _ => None,
        }
    }

    /// Whether a fade is under way (input waits for it).
    fn fading(&self) -> bool {
        self.leaving.is_some() || self.realtime - self.entered_at < FADE_SECONDS
    }

    fn act(&mut self, action: Option<MenuAction>) {
        match action {
            Some(MenuAction::NewGame) => self.leave(Change::NewGame),
            Some(MenuAction::Resume(id)) => {
                if self.leaving.is_none()
                    && let Screen::Menu(menu) = &self.screen
                {
                    self.opening = Opening::start(&menu.store, &id);
                }
                self.leave(Change::Resume(id));
            }
            Some(MenuAction::Exit) => self.requests.push(ShellRequest::Exit),
            Some(MenuAction::OpenUrl(url)) => {
                self.requests.push(ShellRequest::OpenUrl(url.to_string()))
            }
            Some(MenuAction::Settings) => self.leave(Change::Settings),
            Some(MenuAction::Mods) => self.leave(Change::Open(Page::Mods)),
            Some(MenuAction::Import) => self.requests.push(ShellRequest::OpenSavegameFile),
            Some(MenuAction::Download { filename, bytes }) => self
                .requests
                .push(ShellRequest::SaveFile { filename, bytes }),
            Some(MenuAction::Changelog) => self.leave(Change::Open(Page::Changelog)),
            Some(MenuAction::Puzzle) => self.leave(Change::Login),
            Some(MenuAction::Language(id)) => {
                // `updateLanguage`, then `performRestart`.
                if self.settings.set("language", SettingValue::Enum(id)) {
                    if let Err(e) = self.settings.save(&self.dir) {
                        eprintln!("shapez: saving the settings failed: {e}");
                    }
                    self.leave(Change::Restart);
                }
            }
            None => {}
        }
    }

    fn act_settings(&mut self, action: Option<SettingsAction>) {
        match action {
            Some(SettingsAction::Back) => self.leave(Change::Back),
            Some(SettingsAction::Open(page)) => self.leave(Change::Open(page)),
            Some(SettingsAction::Restart) => {
                if let Screen::Settings(s) = &self.screen {
                    self.settings = s.settings.clone();
                }
                self.leave(Change::Restart);
            }
            Some(SettingsAction::Changed(id)) => {
                if let Screen::Settings(s) = &self.screen {
                    self.settings = s.settings.clone();
                }
                // `changeCb`s: what takes effect while the screen shows.
                match id {
                    "uiScale" => set_ui_scale(self.settings.ui_scale() as f32),
                    "fullscreen" => self
                        .requests
                        .push(ShellRequest::Fullscreen(self.settings.bool("fullscreen"))),
                    _ => {}
                }
            }
            None => {}
        }
    }

    /// Runs `f` on the overlay with a canvas over the game's assets, then
    /// acts on what it returns; false without an overlay.
    fn with_overlay(
        &mut self,
        f: impl FnOnce(&mut Overlay, &Canvas) -> Option<OverlayAction>,
    ) -> bool {
        let (Screen::Game(g), Some((overlay, _))) = (&mut self.screen, &mut self.overlay) else {
            return false;
        };
        let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
        if let Some(action) = f(overlay, &canvas) {
            self.act_overlay(action);
        }
        true
    }

    /// Floats `overlay` over the game, hovered where the pointer is.
    fn show_overlay(&mut self, mut overlay: Overlay) {
        let Screen::Game(g) = &mut self.screen else {
            return;
        };
        if self.overlay.is_none() {
            // The game takes no input while the page is up.
            g.release_all_keys();
            self.overlay_over_pause = g.settings_menu.visible;
            g.settings_menu.close();
        }
        if let Some(m) = self.mouse {
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            match &mut overlay {
                Overlay::Settings(st) => st.mouse_move(&canvas, m, self.realtime),
                Overlay::Textual { screen, .. } => screen.mouse_move(&canvas, m, self.realtime),
            }
        }
        // Going between pages of the overlay doesn't fade the backdrop
        // in again.
        let at = match &self.overlay {
            Some(_) => self.realtime - 1.0,
            None => self.realtime,
        };
        self.overlay = Some((overlay, at));
    }

    /// The pause menu's settings button: the settings over the game.
    fn open_settings_overlay(&mut self) {
        let mut screen = SettingsScreen::new(self.settings.clone(), self.dir.clone());
        screen.overlay = true;
        self.show_overlay(Overlay::Settings(Box::new(screen)));
    }

    fn open_textual_overlay(&mut self, page: Page, from_settings: bool) {
        let mut screen = TextualScreen::new(page, self.settings.clone(), self.dir.clone());
        screen.overlay = true;
        self.show_overlay(Overlay::Textual {
            screen: Box::new(screen),
            from_settings,
        });
    }

    /// Takes the overlay's settings as the app's (it saves them itself).
    fn sync_overlay_settings(&mut self) {
        match &self.overlay {
            Some((Overlay::Settings(st), _)) => self.settings = st.settings.clone(),
            Some((Overlay::Textual { screen, .. }, _)) => self.settings = screen.settings.clone(),
            None => {}
        }
    }

    /// Back from the overlay: the game, with the settings applied, and the
    /// pause menu again if it was open.
    fn close_overlay(&mut self) {
        self.sync_overlay_settings();
        self.overlay = None;
        if let Screen::Game(g) = &mut self.screen {
            g.apply_settings(&self.settings);
            if std::mem::take(&mut self.overlay_over_pause) {
                g.settings_menu.show(&g.world, self.realtime);
            }
            if let Some(m) = self.mouse {
                g.mouse_move(m);
            }
        }
    }

    fn act_overlay(&mut self, action: OverlayAction) {
        match action {
            OverlayAction::Settings(Some(SettingsAction::Back)) => self.close_overlay(),
            OverlayAction::Textual(Some(TextualAction::OpenUrl(url))) => {
                self.requests.push(ShellRequest::OpenUrl(url))
            }
            OverlayAction::Settings(Some(SettingsAction::Open(page))) => {
                self.sync_overlay_settings();
                self.open_textual_overlay(page, true);
            }
            OverlayAction::Settings(Some(SettingsAction::Restart)) => {
                self.sync_overlay_settings();
                self.overlay = None;
                self.overlay_over_pause = false;
                self.leave(Change::Restart);
            }
            OverlayAction::Settings(Some(SettingsAction::Changed(id))) => {
                self.sync_overlay_settings();
                // Applied to the game underneath at once (it shows).
                if let Screen::Game(g) = &mut self.screen {
                    g.apply_settings(&self.settings);
                }
                match id {
                    "uiScale" => set_ui_scale(self.settings.ui_scale() as f32),
                    "fullscreen" => self
                        .requests
                        .push(ShellRequest::Fullscreen(self.settings.bool("fullscreen"))),
                    _ => {}
                }
            }
            OverlayAction::Textual(Some(TextualAction::Back)) => {
                self.sync_overlay_settings();
                match &self.overlay {
                    Some((
                        Overlay::Textual {
                            from_settings: true,
                            ..
                        },
                        _,
                    )) => self.open_settings_overlay(),
                    _ => self.close_overlay(),
                }
            }
            OverlayAction::Textual(Some(TextualAction::KeybindingsChanged)) => {
                self.sync_overlay_settings()
            }
            OverlayAction::Settings(None) | OverlayAction::Textual(None) => {}
        }
    }

    fn act_textual(&mut self, action: Option<TextualAction>) {
        match action {
            Some(TextualAction::Back) => self.leave(Change::TextualBack),
            Some(TextualAction::OpenUrl(url)) => self.requests.push(ShellRequest::OpenUrl(url)),
            Some(TextualAction::KeybindingsChanged) => {
                if let Screen::Textual(t) = &self.screen {
                    self.settings = t.settings.clone();
                }
            }
            None => {}
        }
    }

    fn act_login(&mut self, action: Option<LoginAction>) {
        match action {
            Some(LoginAction::Finish) => self.leave(Change::PuzzleMenu {
                queue: Vec::new(),
                error: None,
            }),
            Some(LoginAction::OpenUrl) => self
                .requests
                .push(ShellRequest::OpenUrl(crate::api::steam_sign_in_url())),
            None => {}
        }
    }

    fn act_puzzle_menu(&mut self, action: Option<PuzzleMenuAction>) {
        match action {
            Some(PuzzleMenuAction::Back) => self.leave(Change::Menu),
            Some(PuzzleMenuAction::Create) => self.leave(Change::Puzzle(PuzzleCreation::Edit)),
            Some(PuzzleMenuAction::Play(puzzle, next)) => {
                self.leave(Change::Puzzle(PuzzleCreation::Play(puzzle, next)))
            }
            None => {}
        }
    }

    fn leave(&mut self, change: Change) {
        if self.leaving.is_none() {
            self.leaving = Some((change, self.realtime));
        }
    }

    /// Swaps the state once the fade-out is done.
    fn change(&mut self, change: Change) {
        let viewport = self.camera.viewport;
        let screen = std::mem::replace(&mut self.screen, Screen::Empty);
        self.screen = match (screen, change) {
            (Screen::Menu(menu), Change::NewGame) => {
                let assets = self.assets.take().expect("the menu holds the assets");
                let mut game = Game::new_game(self.seed, assets, viewport, self.dpr);
                game.savegame = Some(Savegame {
                    store: menu.into_store(),
                    internal_id: None,
                });
                self.enter_game(game)
            }
            (Screen::Menu(menu), Change::Resume(id)) => {
                // Loaded during the fade; without a thread, now.
                let loaded = self.opening.take().and_then(Opening::finish);
                let store = menu.into_store();
                let loaded = loaded.unwrap_or_else(|| store.load(&id, TICK_RATE));
                match self.open_game(store, id, loaded) {
                    Ok(screen) => screen,
                    Err((store, e)) => {
                        // `resumeGame`'s catch: back on the menu with a dialog.
                        let mut menu = self.new_menu(store);
                        menu.show_load_failure(&e, self.realtime);
                        Screen::Menu(Box::new(menu))
                    }
                }
            }
            (Screen::Menu(menu), Change::Settings) => {
                self.return_to = Some(ReturnTo::Menu(menu.into_store()));
                self.new_settings()
            }
            (Screen::Game(game), Change::Settings) if game.creation.is_some() => {
                // A puzzle isn't saved: back from the settings starts it
                // again from its creation payload.
                let creation = game.creation.clone().expect("checked");
                let (assets, _) = game.into_parts();
                self.assets = Some(assets);
                self.return_to = Some(ReturnTo::Puzzle(creation));
                self.new_settings()
            }
            (Screen::Game(mut game), Change::Settings) => {
                // `saveThenGoToState("SettingsState")`.
                let saved = game.save();
                let (assets, savegame) = game.into_parts();
                self.assets = Some(assets);
                match (saved, savegame) {
                    (
                        Ok(()),
                        Some(Savegame {
                            store,
                            internal_id: Some(id),
                        }),
                    ) => {
                        self.return_to = Some(ReturnTo::Game(store, id));
                        self.new_settings()
                    }
                    (saved, savegame) => {
                        if let Err(e) = saved {
                            eprintln!("saving failed: {e}");
                        }
                        // Without a savegame to come back to, the settings
                        // go back to the menu.
                        match savegame.map(|sg| sg.store) {
                            Some(store) => {
                                self.return_to = Some(ReturnTo::Menu(store));
                                self.new_settings()
                            }
                            None => match SaveStore::open(self.dir.clone()) {
                                Ok(store) => {
                                    self.return_to = Some(ReturnTo::Menu(store));
                                    self.new_settings()
                                }
                                Err(e) => {
                                    eprintln!("shapez: can't open the savegames: {e}");
                                    self.requests.push(ShellRequest::Exit);
                                    Screen::Empty
                                }
                            },
                        }
                    }
                }
            }
            (Screen::Settings(settings), Change::Back) => {
                self.settings = settings.settings.clone();
                match self.return_to.take() {
                    Some(ReturnTo::Game(store, id)) => match self.load_game(store, id) {
                        Ok(screen) => screen,
                        Err((store, e)) => {
                            let mut menu = self.new_menu(store);
                            menu.show_load_failure(&e, self.realtime);
                            Screen::Menu(Box::new(menu))
                        }
                    },
                    Some(ReturnTo::Menu(store)) => Screen::Menu(Box::new(self.new_menu(store))),
                    Some(ReturnTo::Puzzle(creation)) => self.start_puzzle(creation),
                    None => match SaveStore::open(self.dir.clone()) {
                        Ok(store) => Screen::Menu(Box::new(self.new_menu(store))),
                        Err(e) => {
                            eprintln!("shapez: can't open the savegames: {e}");
                            self.requests.push(ShellRequest::Exit);
                            Screen::Empty
                        }
                    },
                }
            }
            (Screen::Menu(menu), Change::Open(page)) => {
                self.textual_back = Some(TextualBack::Menu(menu.into_store()));
                self.new_textual(page)
            }
            (Screen::Settings(settings), Change::Open(page)) => {
                self.settings = settings.settings.clone();
                self.textual_back = Some(TextualBack::Settings);
                self.new_textual(page)
            }
            (Screen::Game(mut game), Change::Open(page)) => {
                // `saveThenGoToState("KeybindingsState", { backToStateId })`.
                let saved = game.save();
                if let Err(e) = &saved {
                    eprintln!("saving failed: {e}");
                }
                let (assets, savegame) = game.into_parts();
                self.assets = Some(assets);
                let back = match savegame {
                    Some(Savegame {
                        store,
                        internal_id: Some(id),
                    }) if saved.is_ok() => Ok(TextualBack::Game(store, id)),
                    Some(sg) => Ok(TextualBack::Menu(sg.store)),
                    None => SaveStore::open(self.dir.clone())
                        .map(TextualBack::Menu)
                        .map_err(|e| e.to_string()),
                };
                match back {
                    Ok(back) => {
                        self.textual_back = Some(back);
                        self.new_textual(page)
                    }
                    Err(e) => {
                        eprintln!("shapez: can't open the savegames: {e}");
                        self.requests.push(ShellRequest::Exit);
                        Screen::Empty
                    }
                }
            }
            (Screen::Textual(textual), Change::TextualBack) => {
                self.settings = textual.settings.clone();
                match self.textual_back.take() {
                    Some(TextualBack::Menu(store)) => Screen::Menu(Box::new(self.new_menu(store))),
                    Some(TextualBack::Game(store, id)) => match self.load_game(store, id) {
                        Ok(screen) => screen,
                        Err((store, e)) => {
                            let mut menu = self.new_menu(store);
                            menu.show_load_failure(&e, self.realtime);
                            Screen::Menu(Box::new(menu))
                        }
                    },
                    Some(TextualBack::Settings) | None => self.new_settings(),
                }
            }
            (Screen::Game(mut game), Change::Menu) => {
                if let Err(e) = game.save() {
                    eprintln!("saving failed: {e}");
                }
                let (assets, savegame) = game.into_parts();
                self.assets = Some(assets);
                let store = match savegame {
                    Some(sg) => sg.store,
                    None => match SaveStore::open(self.dir.clone()) {
                        Ok(store) => store,
                        Err(e) => {
                            eprintln!("shapez: can't open the savegames: {e}");
                            self.requests.push(ShellRequest::Exit);
                            self.screen = Screen::Empty;
                            return;
                        }
                    },
                };
                Screen::Menu(Box::new(self.new_menu(store)))
            }
            (Screen::Menu(menu), Change::Restart) => {
                self.apply_language();
                Screen::Menu(Box::new(self.new_menu(menu.into_store())))
            }
            (Screen::Settings(_), Change::Restart) => {
                // The game was saved on the way to the settings; a restart
                // starts on the menu.
                let store = match self.return_to.take() {
                    Some(ReturnTo::Game(store, _) | ReturnTo::Menu(store)) => Ok(store),
                    Some(ReturnTo::Puzzle(_)) | None => {
                        SaveStore::open(self.dir.clone()).map_err(|e| e.to_string())
                    }
                };
                self.apply_language();
                match store {
                    Ok(store) => Screen::Menu(Box::new(self.new_menu(store))),
                    Err(e) => {
                        eprintln!("shapez: can't open the savegames: {e}");
                        self.requests.push(ShellRequest::Exit);
                        Screen::Empty
                    }
                }
            }
            (Screen::Game(mut game), Change::Restart) => {
                // A language change from the settings over the game: saved,
                // then the app starts over on the menu.
                if game.creation.is_none()
                    && let Err(e) = game.save()
                {
                    eprintln!("saving failed: {e}");
                }
                let (assets, savegame) = game.into_parts();
                self.assets = Some(assets);
                let store = match savegame {
                    Some(sg) => Ok(sg.store),
                    None => SaveStore::open(self.dir.clone()).map_err(|e| e.to_string()),
                };
                self.apply_language();
                match store {
                    Ok(store) => Screen::Menu(Box::new(self.new_menu(store))),
                    Err(e) => {
                        eprintln!("shapez: can't open the savegames: {e}");
                        self.requests.push(ShellRequest::Exit);
                        Screen::Empty
                    }
                }
            }
            (Screen::Menu(_), Change::Login) => {
                // The savegames are opened again on the way back.
                let mut login = LoginScreen::new(self.dark(), Some(self.dir.clone()));
                if let Some(m) = self.mouse {
                    let canvas = Canvas::new(
                        &mut self.scratch,
                        self.assets.as_mut().expect("the login holds the assets"),
                        self.camera,
                        self.dpr,
                    );
                    login.mouse_move(&canvas, m, self.realtime);
                }
                Screen::Login(Box::new(login))
            }
            (Screen::Login(_) | Screen::PuzzleMenu(_), Change::PuzzleMenu { queue, error }) => {
                self.new_puzzle_menu(queue, error)
            }
            (Screen::Game(game), Change::PuzzleMenu { queue, error }) => {
                let (assets, _) = game.into_parts();
                self.assets = Some(assets);
                self.new_puzzle_menu(queue, error)
            }
            (Screen::PuzzleMenu(_), Change::Menu) => match SaveStore::open(self.dir.clone()) {
                Ok(store) => Screen::Menu(Box::new(self.new_menu(store))),
                Err(e) => {
                    eprintln!("shapez: can't open the savegames: {e}");
                    self.requests.push(ShellRequest::Exit);
                    Screen::Empty
                }
            },
            (Screen::PuzzleMenu(_), Change::Puzzle(creation)) => self.start_puzzle(creation),
            (screen, _) => screen,
        };
        if matches!(self.screen, Screen::Game(_)) {
            // What the menu, reading the save and the first frames took and
            // freed goes back to the system, on the side, once they're done:
            // 40 MB that a thread's heap would keep.
            let _ = std::thread::Builder::new().spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(1));
                crate::window::release_freed_memory();
            });
        }
        // A game is there at once: `InGameState` has no fade-in
        // (`getHasFadeIn`); in CE its loading page goes and the game shows.
        self.entered_at = match self.screen {
            Screen::Game(_) => self.realtime - FADE_SECONDS,
            _ => self.realtime,
        };
    }

    /// The preload state's "Initializing language": a stored
    /// `auto-detect` becomes the system's language (`autoDetectLanguageId`,
    /// saved), then the strings switch to it (`updateApplicationLanguage`).
    pub fn init_language(&mut self) {
        if self.settings.enum_id("language") == "auto-detect" {
            let id = system_language();
            if self
                .settings
                .set("language", SettingValue::Enum(id.to_string()))
                && let Err(e) = self.settings.save(&self.dir)
            {
                eprintln!("shapez: saving the settings failed: {e}");
            }
        }
        self.apply_language();
        // The menu was opened before the language was known: its flag
        // (`data-languageicon`) is read from the setting once resolved.
        if let Screen::Menu(menu) = &mut self.screen {
            menu.language = self.settings.enum_id("language").to_string();
        }
    }

    /// Switches the strings to the stored language (in the browser, once
    /// its file is here: English until then, see [`Shell::frame`]).
    fn apply_language(&mut self) {
        let id = self.settings.enum_id("language");
        self.language_wanted = translations::is_on_its_way(id);
        if self.language_wanted {
            translations::want(id);
        }
        let id = if self.language_wanted { "en" } else { id };
        if let Err(e) = translations::set_language_id(id) {
            eprintln!("shapez: can't load the language: {e}");
        }
    }

    fn dark(&self) -> bool {
        self.settings.enum_id("theme") == "dark"
    }

    /// `PuzzleMenuState` with its payload, with the pointer where it is.
    fn new_puzzle_menu(&mut self, queue: Vec<i64>, error: Option<(String, String)>) -> Screen {
        let mut menu = PuzzleMenuScreen::new(self.dark(), queue, error, self.realtime);
        if let Some(m) = self.mouse {
            let canvas = Canvas::new(
                &mut self.scratch,
                self.assets
                    .as_mut()
                    .expect("the puzzle menu holds the assets"),
                self.camera,
                self.dpr,
            );
            menu.mouse_move(&canvas, m, self.realtime);
        }
        Screen::PuzzleMenu(Box::new(menu))
    }

    /// `InGameState` in a puzzle mode. A puzzle that doesn't load goes back
    /// to the puzzle menu with `puzzleLoadError`.
    fn start_puzzle(&mut self, creation: PuzzleCreation) -> Screen {
        let assets = self.assets.take().expect("the menu holds the assets");
        let viewport = self.camera.viewport;
        match creation {
            PuzzleCreation::Edit => {
                let game = Game::new_puzzle_edit(assets, viewport, self.dpr);
                self.enter_game(game)
            }
            PuzzleCreation::Play(puzzle, next) => {
                match Game::new_puzzle_play(*puzzle, next, assets, viewport, self.dpr) {
                    Ok(game) => self.enter_game(game),
                    Err(failed) => {
                        let (assets, e) = *failed;
                        self.assets = Some(assets);
                        let error = (
                            translations::t("dialogs.puzzleLoadError.title"),
                            format!("{} {e}", translations::t("dialogs.puzzleLoadError.desc")),
                        );
                        self.new_puzzle_menu(Vec::new(), Some(error))
                    }
                }
            }
        }
    }

    /// The main menu over `store`, with the pointer where it is.
    fn new_menu(&mut self, store: SaveStore) -> MainMenu {
        let mut menu = MainMenu::new(store, self.realtime);
        menu.set_dark(self.settings.enum_id("theme") == "dark");
        menu.language = self.settings.enum_id("language").to_string();
        if let Some(m) = self.mouse {
            let canvas = Canvas::new(
                &mut self.scratch,
                self.assets.as_mut().expect("the menu holds the assets"),
                self.camera,
                self.dpr,
            );
            menu.mouse_move(&canvas, m, self.realtime);
        }
        menu
    }

    fn new_settings(&mut self) -> Screen {
        let mut screen = SettingsScreen::new(self.settings.clone(), self.dir.clone());
        if let Some(m) = self.mouse {
            let canvas = Canvas::new(
                &mut self.scratch,
                self.assets.as_mut().expect("the settings hold the assets"),
                self.camera,
                self.dpr,
            );
            screen.mouse_move(&canvas, m, self.realtime);
        }
        Screen::Settings(Box::new(screen))
    }

    fn new_textual(&mut self, page: Page) -> Screen {
        let mut screen = TextualScreen::new(page, self.settings.clone(), self.dir.clone());
        if let Some(m) = self.mouse {
            let canvas = Canvas::new(
                &mut self.scratch,
                self.assets
                    .as_mut()
                    .expect("the textual states hold the assets"),
                self.camera,
                self.dpr,
            );
            screen.mouse_move(&canvas, m, self.realtime);
        }
        Screen::Textual(Box::new(screen))
    }

    /// Loads savegame `id` and starts it, or hands the store back with the
    /// error.
    fn load_game(&mut self, store: SaveStore, id: String) -> Result<Screen, (SaveStore, String)> {
        let loaded = store.load(&id, TICK_RATE);
        self.open_game(store, id, loaded)
    }

    /// The game a savegame loaded as, or why it didn't with the store back.
    fn open_game(
        &mut self,
        store: SaveStore,
        id: String,
        loaded: Result<Loaded, StoreError>,
    ) -> Result<Screen, (SaveStore, String)> {
        match loaded {
            Ok(loaded) => {
                let assets = self.assets.take().expect("the menu holds the assets");
                let mut game = Game::new(
                    loaded.world,
                    loaded.extras,
                    assets,
                    self.camera.viewport,
                    self.dpr,
                    Some(Savegame {
                        store,
                        internal_id: Some(id),
                    }),
                );
                game.show_load_report(&loaded.report);
                Ok(self.enter_game(game))
            }
            Err(e) => Err((store, e.to_string())),
        }
    }

    fn enter_game(&mut self, mut game: Game) -> Screen {
        game.apply_settings(&self.settings);
        game.focused = self.focused;
        if let Some(m) = self.mouse {
            game.mouse_move(m);
        }
        Screen::Game(Box::new(game))
    }

    pub fn resize(&mut self, viewport: [f32; 2], dpr: f32) {
        self.camera.viewport = viewport;
        self.dpr = dpr;
        if let Screen::Game(g) = &mut self.screen {
            g.resize(viewport, dpr);
        }
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if let Screen::Game(g) = &mut self.screen {
            g.focused = focused;
            if !focused {
                g.release_all_keys();
            }
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        match &mut self.screen {
            Screen::Game(g) => g.save().and_then(|()| g.flush_saves()),
            Screen::Menu(_)
            | Screen::Settings(_)
            | Screen::Textual(_)
            | Screen::Login(_)
            | Screen::PuzzleMenu(_)
            | Screen::Empty => Ok(()),
        }
    }

    pub fn key_down(&mut self, key: Key) {
        if let (Screen::Game(_), Some((overlay, _))) = (&self.screen, &mut self.overlay) {
            let action = match overlay {
                Overlay::Settings(st) => OverlayAction::Settings(st.key_down(key, self.realtime)),
                Overlay::Textual { screen, .. } => {
                    OverlayAction::Textual(screen.key_down(key, self.realtime))
                }
            };
            self.act_overlay(action);
            return;
        }
        let fading = self.fading();
        match &mut self.screen {
            Screen::Game(g) => g.key_down(key),
            Screen::Menu(m) => {
                if !fading {
                    let action = m.key_down(key, self.realtime);
                    self.act(action);
                }
            }
            Screen::Settings(st) => {
                if !fading {
                    let action = st.key_down(key, self.realtime);
                    self.act_settings(action);
                }
            }
            Screen::Textual(tx) => {
                if !fading {
                    let action = tx.key_down(key, self.realtime);
                    self.act_textual(action);
                }
            }
            Screen::Login(l) => {
                if !fading {
                    let action = l.key_down(key, self.realtime);
                    self.act_login(action);
                }
            }
            Screen::PuzzleMenu(p) => {
                if !fading {
                    let action = p.key_down(key, self.realtime);
                    self.act_puzzle_menu(action);
                }
            }
            Screen::Empty => {}
        }
    }

    /// Text a key typed (for a focused text box).
    pub fn text_input(&mut self, text: &str) {
        match &mut self.screen {
            Screen::Game(g) => g.text_input(text),
            Screen::Menu(m) => m.text_input(text, self.realtime),
            Screen::Login(l) => l.text_input(text, self.realtime),
            Screen::PuzzleMenu(p) => p.text_input(text, self.realtime),
            _ => {}
        }
    }

    pub fn key_up(&mut self, key: Key) {
        match &mut self.screen {
            Screen::Game(g) => g.key_up(key),
            Screen::Menu(m) => m.key_up(key),
            Screen::Login(l) => l.key_up(key),
            Screen::PuzzleMenu(p) => p.key_up(key),
            _ => {}
        }
    }

    /// The file picked for the menu's import (`None`: cancelled).
    pub fn import_savegame(&mut self, file: Option<Result<Vec<u8>, String>>) {
        if let Screen::Menu(m) = &mut self.screen {
            m.import(file, self.realtime);
        }
    }

    pub fn sync_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool) {
        if let Screen::Game(g) = &mut self.screen {
            g.sync_modifiers(shift, ctrl, alt);
        }
    }

    pub fn mouse_move(&mut self, pos: [f32; 2]) {
        self.mouse = Some(pos);
        let now = self.realtime;
        if self.with_overlay(|overlay, canvas| {
            match overlay {
                Overlay::Settings(st) => st.mouse_move(canvas, pos, now),
                Overlay::Textual { screen, .. } => screen.mouse_move(canvas, pos, now),
            }
            None
        }) {
            return;
        }
        match &mut self.screen {
            Screen::Game(g) => g.mouse_move(pos),
            Screen::Menu(m) => {
                let assets = self.assets.as_mut().expect("the menu holds the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                m.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::Settings(st) => {
                let assets = self.assets.as_mut().expect("the settings hold the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                st.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::Textual(tx) => {
                let assets = self
                    .assets
                    .as_mut()
                    .expect("the textual states hold the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                tx.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::Login(l) => {
                let assets = self.assets.as_mut().expect("the login holds the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                l.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::PuzzleMenu(p) => {
                let assets = self
                    .assets
                    .as_mut()
                    .expect("the puzzle menu holds the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                p.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::Empty => {}
        }
    }

    /// `checkPreventDoubleMouse`: mouse events within a second of a touch
    /// are the touch's echo and are dropped.
    pub fn mouse_after_touch(&self) -> bool {
        self.last_touch.is_some_and(|t| self.realtime - t < 1.0)
    }

    /// A finger (`onTouchStart`/`onTouchMove`/`onTouchEnd`): one finger is
    /// the left button, a second one pinches the map instead.
    pub fn touch(&mut self, id: u64, phase: TouchPhase, pos: [f32; 2]) {
        self.last_touch = Some(self.realtime);
        let game = matches!(self.screen, Screen::Game(_));
        match phase {
            TouchPhase::Started => {
                self.touches.retain(|(t, _)| *t != id);
                self.touches.push((id, pos));
                match self.touches.len() {
                    1 => {
                        // A DOM button is hovered by the finger; the map's
                        // canvas only sees the press.
                        if !game {
                            self.mouse_move(pos);
                        }
                        self.mouse_down(pos, MouseButton::Left);
                    }
                    2 => {
                        if let Screen::Game(g) = &mut self.screen {
                            g.start_pinch([self.touches[0].1, self.touches[1].1]);
                        }
                    }
                    _ => {}
                }
            }
            TouchPhase::Moved => {
                if let Some(t) = self.touches.iter_mut().find(|(t, _)| *t == id) {
                    t.1 = pos;
                }
                match self.touches.len() {
                    1 => self.mouse_move(pos),
                    2 => {
                        if let Screen::Game(g) = &mut self.screen {
                            g.pinch([self.touches[0].1, self.touches[1].1]);
                        }
                    }
                    _ => {}
                }
            }
            TouchPhase::Ended => {
                // Every lifted finger is a `touchend`, the stop handler and
                // the up handlers at its position.
                self.touches.retain(|(t, _)| *t != id);
                self.mouse_up(pos, MouseButton::Left);
            }
        }
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
        if let (Screen::Game(_), Some((overlay, _))) = (&self.screen, &mut self.overlay) {
            match overlay {
                Overlay::Settings(st) => st.mouse_left(self.realtime),
                Overlay::Textual { screen, .. } => screen.mouse_left(self.realtime),
            }
            return;
        }
        match &mut self.screen {
            Screen::Game(g) => g.mouse_left(),
            Screen::Menu(m) => m.mouse_left(self.realtime),
            Screen::Settings(st) => st.mouse_left(self.realtime),
            Screen::Textual(tx) => tx.mouse_left(self.realtime),
            Screen::Login(l) => l.mouse_left(),
            Screen::PuzzleMenu(p) => p.mouse_left(),
            Screen::Empty => {}
        }
    }

    pub fn mouse_down(&mut self, pos: [f32; 2], button: MouseButton) {
        let now = self.realtime;
        if self.with_overlay(|overlay, canvas| match overlay {
            Overlay::Settings(st) => {
                if button == MouseButton::Left {
                    st.mouse_down(canvas, pos, now);
                }
                None
            }
            // The change keybinding dialog takes every mouse button.
            Overlay::Textual { screen, .. } => Some(OverlayAction::Textual(
                screen.mouse_down(canvas, pos, button, now),
            )),
        }) {
            return;
        }
        let fading = self.fading();
        match &mut self.screen {
            Screen::Game(g) => g.mouse_down(pos, button),
            Screen::Menu(m) => {
                if !fading && button == MouseButton::Left {
                    let assets = self.assets.as_mut().expect("the menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    m.mouse_down(&canvas, pos, self.realtime);
                }
            }
            Screen::Settings(st) => {
                if !fading && button == MouseButton::Left {
                    let assets = self.assets.as_mut().expect("the settings hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    st.mouse_down(&canvas, pos, self.realtime);
                }
            }
            Screen::Textual(tx) => {
                // The change keybinding dialog takes every mouse button.
                if !fading {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the textual states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = tx.mouse_down(&canvas, pos, button, self.realtime);
                    self.act_textual(action);
                }
            }
            Screen::Login(l) => {
                if !fading && button == MouseButton::Left {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the puzzle states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    l.mouse_down(&canvas, pos, self.realtime);
                }
            }
            Screen::PuzzleMenu(p) => {
                if !fading {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the puzzle states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = p.mouse_down(&canvas, pos, button, self.realtime);
                    self.act_puzzle_menu(action);
                }
            }
            Screen::Empty => {}
        }
    }

    pub fn mouse_up(&mut self, pos: [f32; 2], button: MouseButton) {
        let now = self.realtime;
        if self.with_overlay(|overlay, canvas| {
            if button != MouseButton::Left {
                return None;
            }
            Some(match overlay {
                Overlay::Settings(st) => OverlayAction::Settings(st.mouse_up(canvas, pos, now)),
                Overlay::Textual { screen, .. } => {
                    OverlayAction::Textual(screen.mouse_up(canvas, pos, now))
                }
            })
        }) {
            return;
        }
        let fading = self.fading();
        match &mut self.screen {
            Screen::Game(g) => {
                g.mouse_up(pos, button);
                // A dialog link (`<a target="_blank">`).
                if let Some(url) = g.dialogs.open_url.take() {
                    self.requests.push(ShellRequest::OpenUrl(url.to_string()));
                }
            }
            Screen::Menu(m) => {
                if !fading && button == MouseButton::Left {
                    let assets = self.assets.as_mut().expect("the menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = m.mouse_up(&canvas, pos, self.realtime);
                    self.act(action);
                }
            }
            Screen::Settings(st) => {
                if !fading && button == MouseButton::Left {
                    let assets = self.assets.as_mut().expect("the settings hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = st.mouse_up(&canvas, pos, self.realtime);
                    self.act_settings(action);
                }
            }
            Screen::Textual(tx) => {
                if !fading && button == MouseButton::Left {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the textual states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = tx.mouse_up(&canvas, pos, self.realtime);
                    self.act_textual(action);
                }
            }
            Screen::Login(l) => {
                if !fading && button == MouseButton::Left {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the puzzle states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = l.mouse_up(&canvas, pos, self.realtime);
                    self.act_login(action);
                }
            }
            Screen::PuzzleMenu(p) => {
                if !fading && button == MouseButton::Left {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the puzzle states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = p.mouse_up(&canvas, pos, self.realtime);
                    self.act_puzzle_menu(action);
                }
            }
            Screen::Empty => {}
        }
    }

    /// Wheel movement, browser sign (positive scrolls down).
    pub fn wheel(&mut self, delta_y: f64) {
        if self.overlay.is_some() && matches!(self.screen, Screen::Game(_)) {
            if let Some(pos) = self.mouse {
                self.with_overlay(|overlay, canvas| {
                    match overlay {
                        Overlay::Settings(st) => st.wheel(canvas, pos, delta_y),
                        Overlay::Textual { screen, .. } => screen.wheel(canvas, pos, delta_y),
                    }
                    None
                });
            }
            return;
        }
        match &mut self.screen {
            Screen::Game(g) => g.wheel(delta_y),
            Screen::Menu(m) => {
                if let Some(pos) = self.mouse {
                    let assets = self.assets.as_mut().expect("the menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    m.wheel(&canvas, pos, delta_y);
                }
            }
            Screen::Settings(st) => {
                if let Some(pos) = self.mouse {
                    let assets = self.assets.as_mut().expect("the settings hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    st.wheel(&canvas, pos, delta_y);
                }
            }
            Screen::Textual(tx) => {
                if let Some(pos) = self.mouse {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the textual states hold the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    tx.wheel(&canvas, pos, delta_y);
                }
            }
            Screen::PuzzleMenu(p) => {
                if let Some(pos) = self.mouse {
                    let assets = self
                        .assets
                        .as_mut()
                        .expect("the puzzle menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    p.wheel(&canvas, pos, delta_y);
                }
            }
            Screen::Login(_) => {}
            Screen::Empty => {}
        }
    }

    /// `onBackgroundTick(dt)` while the window is hidden: only the game
    /// runs (other states do nothing), and nothing is drawn.
    pub fn background_frame(&mut self, dt_ms: f64) {
        if matches!(self.screen, Screen::Game(_)) {
            self.frame(dt_ms);
        }
    }

    pub fn frame(&mut self, dt_ms: f64) {
        self.realtime += dt_ms.clamp(0.0, 1000.0) / 1000.0;
        crate::api::tick(self.realtime);
        if self.language_wanted && !translations::is_on_its_way(self.settings.enum_id("language")) {
            self.apply_language();
        }
        if let Screen::Game(g) = &mut self.screen {
            g.frame(dt_ms);
            if let Some(request) = g.request.take() {
                match request {
                    StateRequest::Menu => self.leave(Change::Menu),
                    StateRequest::Settings => self.open_settings_overlay(),
                    StateRequest::Keybindings => {
                        self.open_textual_overlay(Page::Keybindings, false)
                    }
                    StateRequest::PuzzleMenu { continue_queue } => {
                        let queue = match (&g.puzzle, continue_queue) {
                            (Some(p), true) => p.next_puzzles.clone(),
                            _ => Vec::new(),
                        };
                        self.leave(Change::PuzzleMenu { queue, error: None });
                    }
                }
            }
        }
        match &mut self.screen {
            Screen::Login(l) => {
                let action = l.update(self.realtime);
                self.act_login(action);
            }
            Screen::PuzzleMenu(p) => {
                let action = p.frame(self.realtime);
                self.act_puzzle_menu(action);
            }
            _ => {}
        }
        // On the frame nearest the fade's end rather than the first after it,
        // which at a low frame rate comes much later.
        let early = (dt_ms / 2000.0).clamp(0.0, 0.02);
        if let Some((_, at)) = &self.leaving
            && self.realtime - at >= FADE_SECONDS - early
        {
            let (change, _) = self.leaving.take().expect("checked");
            self.change(change);
        }
    }

    /// Builds this frame's draw list (see [`Shell::list`]).
    pub fn draw(&mut self) {
        let fade = self.fade_amount();
        let page_bg = self.page_background();
        self.list.clear();
        let list = match &mut self.screen {
            Screen::Game(g) => {
                g.draw();
                if let Some((overlay, at)) = &self.overlay {
                    let mut canvas = Canvas::new(&mut g.list, &mut g.assets, self.camera, self.dpr);
                    let [w, h] = self.camera.viewport;
                    let full = Rect::new(0.0, 0.0, w, h);
                    // The game frosted under the page (blurred here, tinted
                    // by the page), fading in like `.ingameDialog`.
                    canvas.backdrop_blur(
                        full,
                        crate::hud::Ui::new([w, h]).r(crate::hud::FROST_BLUR_REM),
                    );
                    let start = canvas.list.len();
                    match overlay {
                        Overlay::Settings(st) => {
                            st.draw(&mut canvas, self.realtime, shapez_save::store::now_ms())
                        }
                        Overlay::Textual { screen, .. } => screen.draw(&mut canvas, self.realtime),
                    }
                    let (_, opacity, _) = crate::dialogs::entrance(self.realtime - at);
                    canvas.list.fade_from(start, opacity);
                }
                &mut g.list
            }
            Screen::Menu(m) => {
                let assets = self.assets.as_mut().expect("the menu holds the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                m.draw(&mut canvas, self.realtime, shapez_save::store::now_ms());
                &mut self.list
            }
            Screen::Settings(st) => {
                let assets = self.assets.as_mut().expect("the settings hold the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                st.draw(&mut canvas, self.realtime, shapez_save::store::now_ms());
                &mut self.list
            }
            Screen::Textual(tx) => {
                let assets = self
                    .assets
                    .as_mut()
                    .expect("the textual states hold the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                tx.draw(&mut canvas, self.realtime);
                &mut self.list
            }
            Screen::Login(l) => {
                let assets = self.assets.as_mut().expect("the login holds the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                l.draw(&mut canvas, self.realtime);
                &mut self.list
            }
            Screen::PuzzleMenu(p) => {
                let assets = self
                    .assets
                    .as_mut()
                    .expect("the puzzle menu holds the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                p.draw(&mut canvas, self.realtime);
                &mut self.list
            }
            Screen::Empty => &mut self.list,
        };
        if fade > 0.0 {
            let [w, h] = self.camera.viewport;
            if list.white.is_some() {
                list.fill(S, Rect::new(0.0, 0.0, w, h), page_bg.with_alpha(fade));
            }
        }
        if let Some([x, y]) = self.pad_pointer
            && list.white.is_some()
        {
            // A diamond, dark with a light middle, readable on any screen.
            let at = |r: f32| Rect::new(x - r, y - r, r * 2.0, r * 2.0);
            let quarter = std::f32::consts::FRAC_PI_4;
            list.fill_rotated(S, at(7.0), quarter, Rgba::hex(0x24252b));
            list.fill_rotated(S, at(4.5), quarter, Rgba::hex(0xffffff));
        }
    }

    /// The draw list [`Shell::draw`] built.
    pub fn list(&self) -> &DrawList {
        match &self.screen {
            Screen::Game(g) => &g.list,
            Screen::Menu(_)
            | Screen::Settings(_)
            | Screen::Textual(_)
            | Screen::Login(_)
            | Screen::PuzzleMenu(_)
            | Screen::Empty => &self.list,
        }
    }

    /// The page background a fade shows: `html`'s, which the theme sets.
    fn page_background(&self) -> Rgba {
        if self.dark() { DARK_PAGE_BG } else { PAGE_BG }
    }

    /// How much of the page background covers the state (0 to 1).
    fn fade_amount(&self) -> f32 {
        let ease_out = |k: f64| 1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(2);
        if let Some((_, at)) = &self.leaving {
            return ease_out((self.realtime - at) / FADE_SECONDS) as f32;
        }
        (1.0 - ease_out((self.realtime - self.entered_at) / FADE_SECONDS)) as f32
    }

    /// The box of a part of the main menu (see [`MainMenu::rect_of`]).
    pub fn menu_rect(&mut self, name: &str) -> Option<Rect> {
        let Screen::Menu(m) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        m.rect_of(&canvas, name)
    }

    /// The box of the main menu's open dialog's button `index`.
    pub fn menu_dialog_button(&mut self, index: usize) -> Option<Rect> {
        let Screen::Menu(m) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        m.dialogs.button_rect(&canvas, index)
    }

    /// The box of a part of the settings screen (see
    /// [`SettingsScreen::rect_of`]).
    pub fn settings_rect(&mut self, name: &str) -> Option<Rect> {
        if let (Screen::Game(g), Some((Overlay::Settings(st), _))) =
            (&mut self.screen, &self.overlay)
        {
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            return st.rect_of(&canvas, name);
        }
        let Screen::Settings(st) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        st.rect_of(&canvas, name)
    }

    /// The box of a part of a textual state (see [`TextualScreen::rect`]).
    pub fn textual_rect(&mut self, name: &str) -> Option<Rect> {
        if let (Screen::Game(g), Some((Overlay::Textual { screen, .. }, _))) =
            (&mut self.screen, &self.overlay)
        {
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            return screen.rect(&canvas, name);
        }
        let Screen::Textual(tx) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        tx.rect(&canvas, name)
    }

    /// The box of a part of the puzzle menu (see
    /// [`PuzzleMenuScreen::rect`]).
    pub fn puzzle_menu_rect(&mut self, name: &str) -> Option<Rect> {
        let Screen::PuzzleMenu(p) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        p.rect(&canvas, name)
    }

    /// The box of the open dialog's text box, on the login or the puzzle
    /// menu.
    pub fn dialog_input_rect(&mut self) -> Option<Rect> {
        let dialogs = match &self.screen {
            Screen::Login(l) => &l.dialogs,
            Screen::PuzzleMenu(p) => &p.dialogs,
            Screen::Menu(m) => &m.dialogs,
            _ => return None,
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        dialogs.input_rect(&canvas)
    }

    /// Scrolls a textual state's box to `y`, for tools.
    pub fn textual_scroll(&mut self, y: f32) {
        if let (Screen::Game(g), Some((Overlay::Textual { screen, .. }, _))) =
            (&mut self.screen, &mut self.overlay)
        {
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            screen.set_scroll(&canvas, y);
            return;
        }
        let Screen::Textual(tx) = &mut self.screen else {
            return;
        };
        let Some(assets) = self.assets.as_mut() else {
            return;
        };
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        tx.set_scroll(&canvas, y);
    }

    /// The box of the settings screen's open option chooser's option
    /// `index`.
    /// The box of the open dialog's button `index` (or, with `option`, its
    /// option `index`) on the menu, the settings or a textual state.
    pub fn dialog_rect(&mut self, index: usize, option: bool) -> Option<Rect> {
        if let (Screen::Game(g), Some((overlay, _))) = (&mut self.screen, &self.overlay) {
            let dialogs = match overlay {
                Overlay::Settings(st) => &st.dialogs,
                Overlay::Textual { screen, .. } => &screen.dialogs,
            };
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            return if option {
                dialogs.option_rect(&canvas, index)
            } else {
                dialogs.button_rect(&canvas, index)
            };
        }
        let dialogs = match &self.screen {
            Screen::Menu(m) => &m.dialogs,
            Screen::Settings(s) => &s.dialogs,
            Screen::Textual(t) => &t.dialogs,
            Screen::Login(l) => &l.dialogs,
            Screen::PuzzleMenu(p) => &p.dialogs,
            _ => return None,
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        if option {
            dialogs.option_rect(&canvas, index)
        } else {
            dialogs.button_rect(&canvas, index)
        }
    }

    pub fn settings_option(&mut self, index: usize) -> Option<Rect> {
        if let (Screen::Game(g), Some((Overlay::Settings(st), _))) =
            (&mut self.screen, &self.overlay)
        {
            let canvas = Canvas::new(&mut self.scratch, &mut g.assets, self.camera, self.dpr);
            return st.dialogs.option_rect(&canvas, index);
        }
        let Screen::Settings(st) = &self.screen else {
            return None;
        };
        let assets = self.assets.as_mut()?;
        let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
        st.dialogs.option_rect(&canvas, index)
    }

    /// The state the app is in, for tests and tools: `"menu"`,
    /// `"settings"` or `"game"`.
    /// `getThemeMusic()` of the current state: the in-game theme once the
    /// game is running, the menu music on every other screen.
    pub fn theme_music(&self) -> Option<crate::audio::Music> {
        match &self.screen {
            // `MUSIC.puzzle` in the puzzle modes and the puzzle menu.
            Screen::Game(g) if g.puzzle.is_some() => Some(crate::audio::Music::Puzzle),
            Screen::PuzzleMenu(_) => Some(crate::audio::Music::Puzzle),
            Screen::Game(_) => Some(crate::audio::Music::Theme),
            Screen::Empty => None,
            _ => Some(crate::audio::Music::Menu),
        }
    }

    pub fn state_name(&self) -> &'static str {
        if let (Screen::Game(_), Some((overlay, _))) = (&self.screen, &self.overlay) {
            return match overlay {
                Overlay::Settings(_) => "settings",
                Overlay::Textual { screen, .. } => page_name(screen.page),
            };
        }
        match &self.screen {
            Screen::Menu(_) => "menu",
            Screen::Settings(_) => "settings",
            Screen::Textual(t) => page_name(t.page),
            Screen::Game(_) => "game",
            Screen::Login(_) => "login",
            Screen::PuzzleMenu(_) => "puzzleMenu",
            Screen::Empty => "none",
        }
    }
}

fn page_name(page: Page) -> &'static str {
    match page {
        Page::Keybindings => "keybindings",
        Page::Mods => "mods",
        Page::About => "about",
        Page::Changelog => "changelog",
    }
}

/// Opens `url` in the default browser.
pub fn open_url(url: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window() {
            let _ = window.open_with_url_and_target(url, "_blank");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    open_url_natively(url);
}

#[cfg(not(target_arch = "wasm32"))]
fn open_url_natively(url: &str) {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = result {
        eprintln!("shapez: couldn't open {url}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_render::translations::t;

    fn temp_saves(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("shapez-shell-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn click(shell: &mut Shell, name: &str) {
        let r = shell.menu_rect(name).unwrap_or_else(|| panic!("no {name}"));
        let (x, y) = r.center();
        shell.mouse_move([x, y]);
        shell.mouse_down([x, y], MouseButton::Left);
        shell.mouse_up([x, y], MouseButton::Left);
    }

    fn run(shell: &mut Shell, ms: f64) {
        let mut left = ms;
        while left > 0.0 {
            shell.frame(16.0);
            left -= 16.0;
        }
    }

    #[test]
    fn a_hidden_window_keeps_the_game_running_but_not_the_menu() {
        let dir = temp_saves("background");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        // The first screen is there at once; one come back to fades in.
        assert!(!shell.fading());
        shell.entered_at = shell.realtime;
        // The menu does nothing in the background: its fade-in waits, so a
        // click right after still does nothing.
        for _ in 0..30 {
            shell.background_frame(33.0);
        }
        click(&mut shell, "main");
        run(&mut shell, 250.0);
        assert_eq!(shell.state_name(), "menu");
        run(&mut shell, 300.0);
        click(&mut shell, "main");
        run(&mut shell, 250.0);
        assert_eq!(shell.state_name(), "game");
        let now = |shell: &Shell| match &shell.screen {
            Screen::Game(g) => g.world.time.now(),
            _ => unreachable!(),
        };
        let before = now(&shell);
        for _ in 0..30 {
            shell.background_frame(1000.0 / 30.0);
        }
        let ran = now(&shell) - before;
        assert!((ran - 1.0).abs() < 0.05, "a second of ticks ran {ran}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn play_continue_and_back_to_the_menu() {
        let dir = temp_saves("cycle");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        // Clicks wait for the menu's fade-in.
        run(&mut shell, 300.0);
        assert_eq!(shell.state_name(), "menu");
        // No savegames: the big button is play, and it starts a game once
        // the menu has faded out.
        click(&mut shell, "main");
        assert_eq!(shell.state_name(), "menu");
        run(&mut shell, 250.0);
        assert_eq!(shell.state_name(), "game");
        // The pause menu's "back to menu" saves and goes back.
        let Screen::Game(g) = &mut shell.screen else {
            unreachable!()
        };
        g.request = Some(StateRequest::Menu);
        run(&mut shell, 300.0);
        assert_eq!(shell.state_name(), "menu");
        let Screen::Menu(m) = &shell.screen else {
            unreachable!()
        };
        assert_eq!(m.games().len(), 1);
        // With a savegame the big button continues it.
        run(&mut shell, 300.0);
        assert!(shell.menu_rect("resume:0").is_some());
        click(&mut shell, "main");
        run(&mut shell, 250.0);
        assert_eq!(shell.state_name(), "game");
        let Screen::Game(g) = &shell.screen else {
            unreachable!()
        };
        assert!(g.savegame.as_ref().unwrap().internal_id.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn menu(shell: &mut Shell) -> &mut MainMenu {
        match &mut shell.screen {
            Screen::Menu(m) => m,
            _ => panic!("not on the menu"),
        }
    }

    #[test]
    fn a_save_opens_behind_the_menus_fade_and_a_broken_one_says_so() {
        let dir = temp_saves("opening");
        let mut store = SaveStore::open(dir.clone()).unwrap();
        let mut world = shapez_sim::World::new_game(7, TICK_RATE, Default::default());
        for _ in 0..90 {
            world.tick();
        }
        store.create(&world, &Default::default()).unwrap();
        store.flush().unwrap();
        drop(store);
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        click(&mut shell, "resume:0");
        assert!(shell.opening.is_some());
        // The menu fades for as long as it did, and the game is there on
        // the frame at its end.
        run(&mut shell, 170.0);
        assert_eq!(shell.state_name(), "menu");
        run(&mut shell, 32.0);
        assert_eq!(shell.state_name(), "game");
        assert!(shell.opening.is_none() && shell.fade_amount() == 0.0);
        let Screen::Game(g) = &mut shell.screen else {
            unreachable!()
        };
        assert!(g.world.time.now() > 1.0, "{}", g.world.time.now());
        g.request = Some(StateRequest::Menu);
        run(&mut shell, 600.0);
        assert_eq!(shell.state_name(), "menu");

        // Every copy of the file spoiled: the menu comes back with the
        // reason, and its savegames can be changed again.
        fn spoil(dir: &std::path::Path) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    spoil(&path);
                } else if e.file_name() != "savegames.json" {
                    std::fs::write(path, b"spoiled").unwrap();
                }
            }
        }
        menu(&mut shell).store.flush().unwrap();
        spoil(&dir);
        click(&mut shell, "resume:0");
        assert!(shell.opening.is_some());
        run(&mut shell, 600.0);
        assert_eq!(shell.state_name(), "menu");
        let d = &menu(&mut shell).dialogs.stack[0];
        assert_eq!(d.title, t("dialogs.gameLoadFailure.title"));
        assert!(d.content.len() > t("dialogs.gameLoadFailure.text").len() + 10);
        menu(&mut shell).dialogs.close_top();
        menu(&mut shell).import(Some(Err("none".into())), 0.0);
        assert!(Arc::get_mut(&mut menu(&mut shell).store).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn savegames_rename_download_and_import() {
        let dir = temp_saves("files");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        click(&mut shell, "main");
        run(&mut shell, 250.0);
        let Screen::Game(g) = &mut shell.screen else {
            unreachable!()
        };
        g.request = Some(StateRequest::Menu);
        run(&mut shell, 600.0);
        assert_eq!(shell.state_name(), "menu");

        // Rename: a name the validator refuses keeps the dialog open.
        click(&mut shell, "rename:0");
        assert!(menu(&mut shell).dialogs.is_open());
        shell.text_input("my base!");
        shell.key_down(Key::Enter);
        shell.key_up(Key::Enter);
        assert!(menu(&mut shell).dialogs.is_open());
        shell.key_down(Key::Code(8));
        shell.key_up(Key::Code(8));
        shell.key_down(Key::Enter);
        shell.key_up(Key::Enter);
        assert!(!menu(&mut shell).dialogs.is_open());
        assert_eq!(menu(&mut shell).games()[0].name.as_deref(), Some("my base"));
        // The name is in the list file, too.
        let reopened = SaveStore::open(dir.clone()).unwrap();
        assert_eq!(reopened.savegames()[0].name.as_deref(), Some("my base"));
        // Escape cancels.
        click(&mut shell, "rename:0");
        shell.text_input("other");
        shell.key_down(Key::Escape);
        shell.key_up(Key::Escape);
        assert!(!menu(&mut shell).dialogs.is_open());
        assert_eq!(menu(&mut shell).games()[0].name.as_deref(), Some("my base"));

        // Download: the game as upstream's file, named after the savegame.
        shell.requests.clear();
        click(&mut shell, "download:0");
        let id = menu(&mut shell).games()[0].internal_id.clone();
        let stored = menu(&mut shell).store.export(&id).unwrap();
        let bytes = match shell.requests.as_slice() {
            [ShellRequest::SaveFile { filename, bytes }] => {
                assert_eq!(filename, "my base.bin");
                bytes.clone()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(bytes, stored);

        // Import: the menu asks for a file, and what comes back becomes a
        // new savegame (or an error dialog).
        shell.requests.clear();
        click(&mut shell, "import");
        assert_eq!(shell.requests, vec![ShellRequest::OpenSavegameFile]);
        // A loading dialog stands behind the picker; Escape can't close it.
        let loading = |shell: &mut Shell| {
            menu(shell)
                .dialogs
                .stack
                .iter()
                .any(|d| d.kind == crate::dialogs::Kind::Loading)
        };
        assert!(loading(&mut shell));
        shell.key_down(Key::Escape);
        shell.key_up(Key::Escape);
        assert!(loading(&mut shell));
        shell.requests.clear();
        run(&mut shell, 100.0);
        shell.import_savegame(None);
        assert!(!menu(&mut shell).dialogs.is_open());
        shell.import_savegame(Some(Ok(bytes)));
        assert_eq!(menu(&mut shell).games().len(), 2);
        let title = menu(&mut shell).dialogs.stack[0].title.clone();
        assert_eq!(title, t("dialogs.importSavegameSuccess.title"));
        menu(&mut shell).dialogs.close_top();
        shell.import_savegame(Some(Ok(b"not a savegame".to_vec())));
        assert_eq!(menu(&mut shell).games().len(), 2);
        let d = &menu(&mut shell).dialogs.stack[0];
        assert_eq!(d.title, t("dialogs.importSavegameError.title"));
        assert!(d.content.starts_with(&format!(
            "{}:<br><br>",
            t("dialogs.importSavegameError.text")
        )));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_menu_says_it_is_an_unofficial_port_and_links_to_its_source() {
        use shapez_render::canvas::{log_text, take_text_log};
        let dir = temp_saves("port-note");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        log_text();
        shell.draw();
        let text = take_text_log();
        assert!(
            text.iter().any(|t| t == crate::main_menu::PORT_NOTE),
            "{text:?}"
        );
        shell.requests.clear();
        click(&mut shell, "port_note");
        run(&mut shell, 100.0);
        assert_eq!(
            shell.requests,
            vec![ShellRequest::OpenUrl(
                crate::main_menu::URL_PORT_SOURCE.to_string()
            )]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_menus_changelog_lists_every_version_and_opens_its_links() {
        use shapez_render::canvas::{log_text, take_text_log};
        let dir = temp_saves("changelog");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        click(&mut shell, "changelog");
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "changelog");
        log_text();
        shell.draw();
        let text = take_text_log();
        assert!(text.iter().any(|t| t == "CHANGELOG"), "{text:?}");
        assert!(text.iter().any(|t| t == "1.5.6"));
        assert!(text.iter().any(|t| t == " | 09.12.2022"));
        // The first entry's "Click here" opens its page.
        let r = shell.textual_rect("link:0").expect("a link");
        shell.requests.clear();
        press_at(&mut shell, r);
        assert_eq!(
            shell.requests,
            vec![ShellRequest::OpenUrl(
                "https://tobspr.io/shapez-2?utm_medium=s1_steam".to_string()
            )]
        );
        // The oldest version is at the bottom of the scroll.
        shell.textual_scroll(f32::MAX);
        log_text();
        shell.draw();
        let text = take_text_log();
        let oldest = crate::changelog_data::CHANGELOG.last().unwrap().version;
        assert!(text.iter().any(|t| t == oldest), "{oldest} in {text:?}");
        let r = shell.textual_rect("back").unwrap();
        press_at(&mut shell, r);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "menu");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn press_at(shell: &mut Shell, r: Rect) {
        let (x, y) = r.center();
        shell.mouse_move([x, y]);
        shell.mouse_down([x, y], MouseButton::Left);
        shell.mouse_up([x, y], MouseButton::Left);
    }

    #[test]
    fn settings_change_save_and_reach_the_game() {
        let dir = temp_saves("settings");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        assert!(shell.settings.bool("vignette"));
        run(&mut shell, 300.0);
        click(&mut shell, "settings");
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "settings");
        // User interface: the vignette's switch (the fourth card).
        let r = shell.settings_rect("category:1").unwrap();
        press_at(&mut shell, r);
        let r = shell.settings_rect("value:3").unwrap();
        press_at(&mut shell, r);
        assert!(!shell.settings.bool("vignette"));
        // Advanced: the autosave interval's chooser, "Disabled" (the
        // sixth option).
        let r = shell.settings_rect("category:3").unwrap();
        press_at(&mut shell, r);
        let r = shell.settings_rect("value:0").unwrap();
        press_at(&mut shell, r);
        let r = shell.settings_option(5).unwrap();
        press_at(&mut shell, r);
        assert_eq!(shell.settings.enum_id("autosaveInterval"), "disabled");
        // Saved at once, in upstream's format.
        let stored = AppSettings::load(&dir);
        assert!(!stored.bool("vignette"));
        assert_eq!(stored.autosave_seconds(), None);
        // Escape goes back to the menu; a new game picks the settings up.
        shell.key_down(Key::Escape);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "menu");
        click(&mut shell, "main");
        run(&mut shell, 450.0);
        let Screen::Game(g) = &mut shell.screen else {
            panic!("not in the game")
        };
        assert!(!g.hud.vignette);
        assert_eq!(g.prefs.autosave_seconds, None);
        // The pause menu's settings button floats the settings over the
        // running game: no save, no reload, and changes reach it at once.
        g.request = Some(StateRequest::Settings);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "settings");
        assert!(matches!(shell.screen, Screen::Game(_)));
        let r = shell.settings_rect("category:1").unwrap();
        press_at(&mut shell, r);
        let r = shell.settings_rect("value:3").unwrap();
        press_at(&mut shell, r);
        assert!(shell.settings.bool("vignette"));
        let Screen::Game(g) = &shell.screen else {
            unreachable!()
        };
        assert!(g.hud.vignette);
        let r = shell.settings_rect("back").unwrap();
        press_at(&mut shell, r);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "game");
        let Screen::Game(g) = &shell.screen else {
            unreachable!()
        };
        assert!(g.savegame.as_ref().unwrap().internal_id.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keybindings_change_save_and_go_back_to_the_settings() {
        let dir = temp_saves("keybindings");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        click(&mut shell, "settings");
        run(&mut shell, 450.0);
        let r = shell.settings_rect("keybindings").unwrap();
        press_at(&mut shell, r);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "keybindings");
        // The back keybinding is built in: its edit button takes no click.
        let r = shell.textual_rect("edit:back").unwrap();
        press_at(&mut shell, r);
        let Screen::Textual(t) = &shell.screen else {
            unreachable!()
        };
        assert!(!t.dialogs.is_open());
        // Edit, then a key (H) binds it and saves at once.
        shell.textual_scroll(300.0);
        let r = shell.textual_rect("edit:exportScreenshot").unwrap();
        press_at(&mut shell, r);
        shell.key_down(Key::Enter);
        let Screen::Textual(t) = &shell.screen else {
            unreachable!()
        };
        assert!(t.dialogs.is_open(), "Enter is ignored");
        shell.key_down(Key::from_code(72));
        let want = vec![("exportScreenshot".to_string(), 72.0)];
        assert_eq!(shell.settings.keybinding_overrides, want);
        assert_eq!(AppSettings::load(&dir).keybinding_overrides, want);
        // A mouse button binds too (the right one is 3); Escape cancels.
        let r = shell.textual_rect("edit:exportScreenshot").unwrap();
        press_at(&mut shell, r);
        shell.key_down(Key::Escape);
        assert_eq!(shell.settings.keybinding_overrides, want);
        press_at(&mut shell, r);
        let (x, y) = r.center();
        shell.mouse_down([x, y], MouseButton::Right);
        assert_eq!(
            shell.settings.keybinding_overrides,
            vec![("exportScreenshot".to_string(), 3.0)]
        );
        // Its reset button clears it.
        let r = shell.textual_rect("resetOne:exportScreenshot").unwrap();
        press_at(&mut shell, r);
        assert!(shell.settings.keybinding_overrides.is_empty());
        assert!(AppSettings::load(&dir).keybinding_overrides.is_empty());
        // Back goes to the settings, which still go back to the menu.
        shell.key_down(Key::Escape);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "settings");
        shell.key_down(Key::Escape);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "menu");
        // The menu's mods button opens the mods, which go back to it.
        click(&mut shell, "mods");
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "mods");
        let r = shell.textual_rect("back").unwrap();
        press_at(&mut shell, r);
        run(&mut shell, 450.0);
        assert_eq!(shell.state_name(), "menu");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The last thing drawn while a state fades is the page background:
    /// light in the light theme, `$darkModeGameBackground` in the dark one
    /// (it faded to near-white in both).
    #[test]
    fn a_fade_shows_the_themes_page_background() {
        for (theme, want) in [("light", PAGE_BG), ("dark", DARK_PAGE_BG)] {
            let dir = temp_saves(&format!("fade-{theme}"));
            let mut settings = AppSettings::default();
            assert!(settings.set("theme", shapez_save::SettingValue::Enum(theme.into())));
            settings.save(&dir).unwrap();
            let assets = Assets::load_default().unwrap();
            let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
            run(&mut shell, 1000.0);
            click(&mut shell, "settings");
            run(&mut shell, 100.0);
            shell.draw();
            let last = shell.list().instances.last().expect("drawn");
            let fade = want.with_alpha(shell.fade_amount()).premultiplied();
            for (got, want) in last.color.iter().zip(fade) {
                assert!(
                    (got - want).abs() < 1e-4,
                    "{theme}: {:?} vs {fade:?}",
                    last.color
                );
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_stored_dark_theme_reaches_the_menu() {
        let dir = temp_saves("dark");
        let mut settings = AppSettings::default();
        assert!(settings.set("theme", shapez_save::SettingValue::Enum("dark".into())));
        settings.save(&dir).unwrap();
        let assets = Assets::load_default().unwrap();
        let shell = Shell::menu(dir, assets, [1280.0, 720.0], 1.0, 7).unwrap();
        let Screen::Menu(menu) = &shell.screen else {
            panic!("not the menu");
        };
        assert!(menu.dark && menu.dialogs.dark);
    }

    #[test]
    fn one_finger_presses_and_pans_two_pinch_and_the_echo_is_dropped() {
        let dir = temp_saves("touch");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        run(&mut shell, 300.0);
        // A tap on the menu's play button is a click.
        let (x, y) = shell.menu_rect("main").unwrap().center();
        shell.touch(1, TouchPhase::Started, [x, y]);
        assert!(shell.mouse_after_touch());
        shell.touch(1, TouchPhase::Ended, [x, y]);
        run(&mut shell, 250.0);
        let camera = |shell: &Shell| match &shell.screen {
            Screen::Game(g) => g.camera,
            _ => panic!("the tap didn't start a game"),
        };
        let start = camera(&shell);
        // One finger drags the map.
        shell.touch(2, TouchPhase::Started, [640.0, 300.0]);
        shell.touch(2, TouchPhase::Moved, [540.0, 300.0]);
        let moved = camera(&shell);
        assert!((moved.center[0] - (start.center[0] + 100.0 / start.zoom)).abs() < 1e-3);
        // A second finger pinches instead: spread to twice the distance.
        shell.touch(3, TouchPhase::Started, [740.0, 300.0]);
        shell.touch(3, TouchPhase::Moved, [940.0, 300.0]);
        shell.touch(2, TouchPhase::Moved, [340.0, 300.0]);
        let pinched = camera(&shell);
        assert!(
            pinched.zoom > moved.zoom * 1.5,
            "{} {}",
            moved.zoom,
            pinched.zoom
        );
        shell.touch(3, TouchPhase::Ended, [940.0, 300.0]);
        shell.touch(2, TouchPhase::Ended, [340.0, 300.0]);
        // The system's emulated mouse events come within the second.
        assert!(shell.mouse_after_touch());
        run(&mut shell, 1100.0);
        assert!(!shell.mouse_after_touch());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_asks_first_and_escape_exits() {
        let dir = temp_saves("delete");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
        // The start applies the `fullscreen` setting (on by default).
        assert_eq!(shell.requests, vec![ShellRequest::Fullscreen(true)]);
        shell.requests.clear();
        run(&mut shell, 300.0);
        click(&mut shell, "main");
        run(&mut shell, 250.0);
        let Screen::Game(g) = &mut shell.screen else {
            unreachable!()
        };
        g.request = Some(StateRequest::Menu);
        run(&mut shell, 500.0);
        let games = |shell: &Shell| match &shell.screen {
            Screen::Menu(m) => m.games().len(),
            _ => unreachable!(),
        };
        let press = |shell: &mut Shell, index: usize| {
            let (x, y) = shell.menu_dialog_button(index).unwrap().center();
            shell.mouse_move([x, y]);
            shell.mouse_down([x, y], MouseButton::Left);
            shell.mouse_up([x, y], MouseButton::Left);
        };
        click(&mut shell, "delete:0");
        // The warning is up. Neither button is bound to Escape, so the
        // dialog takes the key and nothing happens.
        shell.key_down(Key::Escape);
        shell.key_up(Key::Escape);
        assert!(shell.requests.is_empty());
        assert!(shell.menu_dialog_button(0).is_some());
        // Cancel keeps the savegame.
        press(&mut shell, 0);
        assert!(shell.menu_dialog_button(0).is_none());
        assert_eq!(games(&shell), 1);
        // `delete:bad:timeout`: delete ignores clicks for a second.
        click(&mut shell, "delete:0");
        press(&mut shell, 1);
        assert_eq!(games(&shell), 1);
        run(&mut shell, 1100.0);
        press(&mut shell, 1);
        assert_eq!(games(&shell), 0);
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("savegame-")
        }));
        // With no dialog, Escape leaves the app.
        shell.key_down(Key::Escape);
        assert_eq!(shell.requests, vec![ShellRequest::Exit]);
        shell.key_up(Key::Escape);
        // In a browser there's no exit button and Escape stays, as in
        // upstream's browser build; the settings button takes the corner.
        shell.requests.clear();
        let exit = shell.menu_rect("exit").unwrap();
        let Screen::Menu(m) = &mut shell.screen else {
            unreachable!()
        };
        m.exit_button = false;
        shell.key_down(Key::Escape);
        shell.key_up(Key::Escape);
        assert_eq!(shell.menu_rect("settings"), Some(exit));
        click(&mut shell, "settings");
        run(&mut shell, 500.0);
        assert!(shell.requests.is_empty());
        assert!(matches!(shell.screen, Screen::Settings(_)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
