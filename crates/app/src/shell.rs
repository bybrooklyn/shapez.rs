//! The app's states (`core/state_manager.js`): the main menu and the game,
//! and the fade between them. Upstream fades the page out over 0.2 s, swaps
//! the state and fades the new one in over 0.2 s (`body` opacity over the
//! `#dee1ea` page background, `ease-out`).

use std::path::PathBuf;

use shapez_render::assets::Assets;
use shapez_render::camera::Camera;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{DrawList, Rect, Rgba};
use shapez_save::store::SaveStore;

use crate::game::{Game, Savegame, StateRequest, TICK_RATE};
use crate::hud::S;
use crate::input::{Key, MouseButton};
use crate::main_menu::{MainMenu, MenuAction};

/// `$mainBgColor`, what shows while a state fades.
const PAGE_BG: Rgba = Rgba::hex(0xdee1ea);
/// Each half of a state change, in seconds.
const FADE_SECONDS: f64 = 0.2;

/// The state the app is in.
pub enum Screen {
    Menu(Box<MainMenu>),
    Game(Box<Game>),
    /// Only while one state is swapped for the next.
    Empty,
}

/// What the app should do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellRequest {
    /// Close the window.
    Exit,
    /// Open a link in the browser.
    OpenUrl(&'static str),
}

/// A state change on its way.
enum Change {
    NewGame,
    Resume(String),
    Menu,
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
    pub focused: bool,
    /// Real time since the app started, in seconds.
    realtime: f64,
    /// A change fading out: what, and when it started.
    leaving: Option<(Change, f64)>,
    /// When the current state started fading in.
    entered_at: f64,
    pub requests: Vec<ShellRequest>,
    seed: i64,
}

impl Shell {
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
        shell.screen = Screen::Menu(Box::new(MainMenu::new(store, 0.0)));
        Ok(shell)
    }

    /// Opens straight into `game`.
    pub fn game(dir: PathBuf, game: Game, seed: i64) -> Shell {
        let (viewport, dpr) = (game.camera.viewport, game.dpr);
        let mut shell = Shell::bare(dir, None, viewport, dpr, seed);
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
        Shell {
            screen: Screen::Empty,
            dir,
            assets,
            list: DrawList::default(),
            scratch: DrawList::default(),
            camera: Camera::new(viewport),
            dpr,
            mouse: None,
            focused: true,
            realtime: 0.0,
            leaving: None,
            entered_at: 0.0,
            requests: Vec::new(),
            seed,
        }
    }

    pub fn camera(&self) -> Camera {
        match &self.screen {
            Screen::Game(g) => g.camera,
            Screen::Menu(_) | Screen::Empty => self.camera,
        }
    }

    pub fn assets_mut(&mut self) -> &mut Assets {
        match &mut self.screen {
            Screen::Game(g) => &mut g.assets,
            Screen::Menu(_) | Screen::Empty => {
                self.assets.as_mut().expect("the menu holds the assets")
            }
        }
    }

    /// Whether a fade is under way (input waits for it).
    fn fading(&self) -> bool {
        self.leaving.is_some() || self.realtime - self.entered_at < FADE_SECONDS
    }

    fn act(&mut self, action: Option<MenuAction>) {
        match action {
            Some(MenuAction::NewGame) => self.leave(Change::NewGame),
            Some(MenuAction::Resume(id)) => self.leave(Change::Resume(id)),
            Some(MenuAction::Exit) => self.requests.push(ShellRequest::Exit),
            Some(MenuAction::OpenUrl(url)) => self.requests.push(ShellRequest::OpenUrl(url)),
            // The settings screen isn't ported yet.
            Some(MenuAction::Settings) | None => {}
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
                    store: menu.store,
                    internal_id: None,
                });
                self.enter_game(game)
            }
            (Screen::Menu(mut menu), Change::Resume(id)) => {
                match menu.store.load(&id, TICK_RATE) {
                    Ok((world, extras)) => {
                        let assets = self.assets.take().expect("the menu holds the assets");
                        let game = Game::new(
                            world,
                            extras,
                            assets,
                            viewport,
                            self.dpr,
                            Some(Savegame {
                                store: menu.store,
                                internal_id: Some(id),
                            }),
                        );
                        self.enter_game(game)
                    }
                    Err(e) => {
                        // `resumeGame`'s catch: back on the menu with a
                        // dialog.
                        menu.show_load_failure(&e.to_string(), self.realtime);
                        Screen::Menu(menu)
                    }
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
                let mut menu = MainMenu::new(store, self.realtime);
                if let Some(m) = self.mouse {
                    let canvas = Canvas::new(
                        &mut self.scratch,
                        self.assets.as_mut().expect("just put back"),
                        self.camera,
                        self.dpr,
                    );
                    menu.mouse_move(&canvas, m, self.realtime);
                }
                Screen::Menu(Box::new(menu))
            }
            (screen, _) => screen,
        };
        self.entered_at = self.realtime;
    }

    fn enter_game(&mut self, mut game: Game) -> Screen {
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
            Screen::Game(g) => g.save(),
            Screen::Menu(_) | Screen::Empty => Ok(()),
        }
    }

    pub fn key_down(&mut self, key: Key) {
        let fading = self.fading();
        match &mut self.screen {
            Screen::Game(g) => g.key_down(key),
            Screen::Menu(m) => {
                if !fading {
                    let action = m.key_down(key, self.realtime);
                    self.act(action);
                }
            }
            Screen::Empty => {}
        }
    }

    pub fn key_up(&mut self, key: Key) {
        if let Screen::Game(g) = &mut self.screen {
            g.key_up(key);
        }
    }

    pub fn sync_modifiers(&mut self, shift: bool, ctrl: bool, alt: bool) {
        if let Screen::Game(g) = &mut self.screen {
            g.sync_modifiers(shift, ctrl, alt);
        }
    }

    pub fn mouse_move(&mut self, pos: [f32; 2]) {
        self.mouse = Some(pos);
        match &mut self.screen {
            Screen::Game(g) => g.mouse_move(pos),
            Screen::Menu(m) => {
                let assets = self.assets.as_mut().expect("the menu holds the assets");
                let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                m.mouse_move(&canvas, pos, self.realtime);
            }
            Screen::Empty => {}
        }
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
        match &mut self.screen {
            Screen::Game(g) => g.mouse_left(),
            Screen::Menu(m) => m.mouse_left(self.realtime),
            Screen::Empty => {}
        }
    }

    pub fn mouse_down(&mut self, pos: [f32; 2], button: MouseButton) {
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
            Screen::Empty => {}
        }
    }

    pub fn mouse_up(&mut self, pos: [f32; 2], button: MouseButton) {
        let fading = self.fading();
        match &mut self.screen {
            Screen::Game(g) => g.mouse_up(pos, button),
            Screen::Menu(m) => {
                if !fading && button == MouseButton::Left {
                    let assets = self.assets.as_mut().expect("the menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    let action = m.mouse_up(&canvas, pos, self.realtime);
                    self.act(action);
                }
            }
            Screen::Empty => {}
        }
    }

    /// Wheel movement, browser sign (positive scrolls down).
    pub fn wheel(&mut self, delta_y: f64) {
        match &mut self.screen {
            Screen::Game(g) => g.wheel(delta_y),
            Screen::Menu(m) => {
                if let Some(pos) = self.mouse {
                    let assets = self.assets.as_mut().expect("the menu holds the assets");
                    let canvas = Canvas::new(&mut self.scratch, assets, self.camera, self.dpr);
                    m.wheel(&canvas, pos, delta_y);
                }
            }
            Screen::Empty => {}
        }
    }

    pub fn frame(&mut self, dt_ms: f64) {
        self.realtime += dt_ms.clamp(0.0, 1000.0) / 1000.0;
        if let Screen::Game(g) = &mut self.screen {
            g.frame(dt_ms);
            if let Some(request) = g.request.take() {
                match request {
                    StateRequest::Menu => self.leave(Change::Menu),
                    // The settings screen isn't ported yet.
                    StateRequest::Settings => {}
                }
            }
        }
        if let Some((_, at)) = &self.leaving
            && self.realtime - at >= FADE_SECONDS
        {
            let (change, _) = self.leaving.take().expect("checked");
            self.change(change);
        }
    }

    /// Builds this frame's draw list (see [`Shell::list`]).
    pub fn draw(&mut self) {
        let fade = self.fade_amount();
        self.list.clear();
        let list = match &mut self.screen {
            Screen::Game(g) => {
                g.draw();
                &mut g.list
            }
            Screen::Menu(m) => {
                let assets = self.assets.as_mut().expect("the menu holds the assets");
                assets.begin_frame();
                let mut canvas = Canvas::new(&mut self.list, assets, self.camera, self.dpr);
                m.draw(&mut canvas, self.realtime, shapez_save::store::now_ms());
                &mut self.list
            }
            Screen::Empty => &mut self.list,
        };
        if fade > 0.0 {
            let [w, h] = self.camera.viewport;
            if list.white.is_some() {
                list.fill(S, Rect::new(0.0, 0.0, w, h), PAGE_BG.with_alpha(fade));
            }
        }
    }

    /// The draw list [`Shell::draw`] built.
    pub fn list(&self) -> &DrawList {
        match &self.screen {
            Screen::Game(g) => &g.list,
            Screen::Menu(_) | Screen::Empty => &self.list,
        }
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

    /// The state the app is in, for tests and tools: `"menu"` or `"game"`.
    pub fn state_name(&self) -> &'static str {
        match self.screen {
            Screen::Menu(_) => "menu",
            Screen::Game(_) => "game",
            Screen::Empty => "none",
        }
    }
}

/// Opens `url` in the default browser.
pub fn open_url(url: &str) {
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

    #[test]
    fn delete_asks_first_and_escape_exits() {
        let dir = temp_saves("delete");
        let assets = Assets::load_default().unwrap();
        let mut shell = Shell::menu(dir.clone(), assets, [1280.0, 720.0], 1.0, 7).unwrap();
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
