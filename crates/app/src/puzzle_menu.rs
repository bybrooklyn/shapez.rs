//! The puzzle DLC's two menu states. `LoginState` (`states/login.js`,
//! `.prefab_LoadingState` in `common.scss`): the spinner and a tip while
//! `clientApi.tryLogin()` asks for the API token. `PuzzleMenuState`
//! (`states/puzzle_menu.js`, `puzzle_menu.scss`): a textual state whose
//! header has load and create buttons, over the category tabs, the search
//! form and the grid of puzzles the server lists.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::format::format_big_number_full;
use shapez_render::text::Align;
use shapez_render::translations::{has, t};
use shapez_sim::item::Item;
use shapez_sim::puzzle::{PuzzleFull, PuzzleMeta};
use shapez_sim::save::json::number_to_string;
use shapez_sim::save::value::Value;
use shapez_sim::shape::Shape;

use crate::api::{self, Pending};
use crate::audio::{self, Sound};
use crate::dialogs::{Answer, Dialogs, Form, Purpose, TextInput, Validator, draw_spinner};
use crate::hud::{S, Ui, text_line, wrap};
use crate::input::{Key, MouseButton};

/// `$mainBgColor` and the dark theme's game background.
const PAGE_LIGHT: Rgba = Rgba::hex(0xdee1ea);
const PAGE_DARK: Rgba = Rgba::hex(0x535866);
/// `.headerBar h1`.
const TITLE_LIGHT: Rgba = Rgba::from_rgba(51, 52, 56, 1.0);
const TITLE_DARK: Rgba = Rgba::hex(0xe2e0db);
/// `$darkModeControlsBackground`.
const DARK_CONTROLS: Rgba = Rgba::from_rgba(72, 76, 88, 1.0);
/// `body { color: #555 }` and the dark `.content { color: #eee }`.
const TEXT_LIGHT: Rgba = Rgba::hex(0x555555);
const TEXT_DARK: Rgba = Rgba::hex(0xeeeeee);
/// `$accentColorBright`, `$accentColorDark`.
const ACCENT_BRIGHT: Rgba = Rgba::hex(0xe1e4ed);
const ACCENT_DARK: Rgba = Rgba::hex(0x7d808a);
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
const GREEN: Rgba = Rgba::hex(0x66bb6a);
const ORANGE: Rgba = Rgba::hex(0xef9d50);
const RED: Rgba = Rgba::hex(0xef5072);
/// The dark theme's category and filter text.
const DARK_LABEL: Rgba = Rgba::hex(0xbbbbc4);
const FORM_TEXT: Rgba = Rgba::hex(0x333333);
const PLACEHOLDER: Rgba = Rgba::hex(0xaaaaaa);
const SCROLL_TRACK: Rgba = Rgba::from_rgba(0, 0, 0, 0.05);
const SCROLL_THUMB: Rgba = Rgba::hex(0xcdd0d4);
const SCROLL_THUMB_HOVER: Rgba = Rgba::hex(0xd8dce0);
/// Chromium's checkbox and select popup.
const CHECK_BORDER: Rgba = Rgba::hex(0x767676);
const CHECK_ON: Rgba = Rgba::hex(0x0075ff);
const POPUP_HOVER: Rgba = Rgba::hex(0x1e90ff);

// ---- login -------------------------------------------------------------------

/// What the login asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginAction {
    /// `finishLoading`: on to the puzzle menu.
    Finish,
    /// Open the Steam sign-in in the browser.
    OpenUrl,
}

/// The token form's text: upstream's, plus the server's own Steam sign-in
/// (the browser build's `ssoSignIn` link), whose address is pasted back.
const LOGIN_DESC: &str = "Enter the Puzzle DLC API token, or sign in with Steam (an account \
     that owns shapez) and paste the address your browser ends up on:";

/// `hintsShown`: the tips shown this session.
static HINTS_SHOWN: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// `T.tips`.
fn tips() -> Vec<String> {
    (0..)
        .map(|i| format!("tips.{i}"))
        .take_while(|k| has(k))
        .map(|k| t(&k))
        .collect()
}

/// `getRandomHint()`: a tip not shown yet this session, if one is left.
fn random_hint() -> String {
    let tips = tips();
    if tips.is_empty() {
        return String::new();
    }
    let pick = || ((crate::game::math_random() * tips.len() as f64) as usize).min(tips.len() - 1);
    let mut shown = HINTS_SHOWN.lock().unwrap();
    for _ in 0..100 * tips.len() {
        let i = pick();
        if !shown.contains(&i) {
            shown.push(i);
            return tips[i].clone();
        }
    }
    tips[pick()].clone()
}

pub struct LoginScreen {
    pub dialogs: Dialogs,
    dark: bool,
    /// `tryLogin()` runs on the first update.
    started: bool,
    hint: String,
    /// `lastHintShown` and `nextHintDuration`, in seconds.
    hint_at: f64,
    hint_duration: f64,
    /// The offline dialog's retry: `setTimeout(tryLogin, 2000)`.
    retry_at: Option<f64>,
    pub mouse: Option<[f32; 2]>,
    held: HashSet<Key>,
    clipboard: Option<crate::clipboard::Clipboard>,
    /// Where a Steam session is kept between runs.
    session_file: Option<PathBuf>,
    /// A sign-in token being traded for a session (`/v1/sso/refresh`);
    /// `true` when it was kept from an earlier run.
    checking: Option<(api::Pending, bool)>,
}

impl LoginScreen {
    pub fn new(dark: bool, dir: Option<PathBuf>) -> LoginScreen {
        let mut dialogs = Dialogs::default();
        dialogs.dark = dark;
        // `.prefab_LoadingState { text-align: center }` reaches its dialogs.
        dialogs.centered = true;
        LoginScreen {
            dialogs,
            dark,
            started: false,
            hint: String::new(),
            hint_at: -1000.0,
            hint_duration: 0.0,
            retry_at: None,
            mouse: None,
            held: HashSet::new(),
            clipboard: None,
            session_file: dir.as_deref().map(api::session_file),
            checking: None,
        }
    }

    /// The tip shown now.
    pub fn hint(&self) -> &str {
        &self.hint
    }

    /// `onEnter`'s `tryLogin()`, the retry timer and `update()`'s tips.
    pub fn update(&mut self, now: f64) -> Option<LoginAction> {
        let mut action = None;
        if !self.started {
            self.started = true;
            action = self.try_login(now);
        }
        if let Some(at) = self.retry_at
            && now >= at
        {
            self.retry_at = None;
            action = action.or(self.try_login(now));
        }
        if let Some(result) = self.checking.as_ref().and_then(|(p, _)| p.poll()) {
            let (_, saved) = self.checking.take().expect("checked above");
            action = action.or(self.on_session(result, saved, now));
        }
        if (now - self.hint_at) * 1000.0 > self.hint_duration {
            self.hint_at = now;
            self.hint = random_hint();
            // 130 words a minute at 5 characters each.
            let len = self.hint.encode_utf16().count() as f64;
            self.hint_duration = (len / 650.0 * 60.0 * 1000.0).max(2500.0);
        }
        action
    }

    /// `tryLogin()`: the dev token, a session that's still running or was
    /// kept from an earlier run, or the token form.
    fn try_login(&mut self, now: f64) -> Option<LoginAction> {
        if let Some(token) = api::dev_token() {
            api::set_token(Some(token));
            return Some(LoginAction::Finish);
        }
        if api::has_session() && api::is_logged_in() {
            return Some(LoginAction::Finish);
        }
        if let Some(token) = self.session_file.as_deref().and_then(api::saved_session) {
            self.checking = Some((api::sso_refresh(&token), true));
            return None;
        }
        self.show_token_form(now);
        None
    }

    fn show_token_form(&mut self, now: f64) {
        let form = Form::new(Vec::new(), "", None, "", Validator::NonEmpty, now);
        self.dialogs.show_form(
            Purpose::ApiLogin,
            "API Login",
            LOGIN_DESC,
            form,
            &["cancel", "steamSignIn", "ok:good"],
            false,
            now,
        );
    }

    /// The reply to trading a sign-in token for a session.
    fn on_session(
        &mut self,
        result: Result<shapez_sim::save::value::Value, String>,
        saved: bool,
        now: f64,
    ) -> Option<LoginAction> {
        let error = match result.as_ref().map(api::refreshed_token) {
            Ok(Some(token)) => {
                api::start_session(token, self.session_file.clone(), now);
                return Some(LoginAction::Finish);
            }
            Ok(None) => "no-token".to_string(),
            Err(e) => e.clone(),
        };
        if let Some(f) = &self.session_file
            && (!saved || api::refusal(&error))
        {
            let _ = shapez_save::fs::remove_file(f);
        }
        if saved && !api::refusal(&error) {
            // The server can't be reached: as when the token form is
            // cancelled, the offline dialog (its retry tries again).
            self.offline(now);
            return None;
        }
        self.dialogs.show_warning(
            Purpose::ApiLoginFailed,
            "Steam sign-in failed",
            &format!(
                "The server didn't accept the sign-in ({error}). Sign in again, \
                 with an account that owns shapez."
            ),
            &["ok:good"],
            now,
        );
        None
    }

    fn offline(&mut self, now: f64) {
        self.dialogs.show_warning(
            Purpose::OfflineMode,
            &t("dialogs.offlineMode.title"),
            &t("dialogs.offlineMode.desc"),
            &["retry", "playOffline:bad"],
            now,
        );
    }

    fn on_answer(&mut self, answer: Answer, now: f64) -> Option<LoginAction> {
        match (answer.purpose, answer.button) {
            (Purpose::ApiLogin, "ok") => {
                let text = self.dialogs.answered_text.take().unwrap_or_default();
                match api::sso_token_from(&text) {
                    Some(token) => {
                        self.checking = Some((api::sso_refresh(&token), false));
                        None
                    }
                    None => {
                        api::set_token(Some(text.trim().to_string()));
                        Some(LoginAction::Finish)
                    }
                }
            }
            (Purpose::ApiLogin, "steamSignIn") => {
                self.show_token_form(now);
                Some(LoginAction::OpenUrl)
            }
            (Purpose::ApiLogin, _) => {
                self.offline(now);
                None
            }
            (Purpose::ApiLoginFailed, _) => {
                self.show_token_form(now);
                None
            }
            (Purpose::OfflineMode, "retry") => {
                self.retry_at = Some(now + 2.0);
                None
            }
            (Purpose::OfflineMode, "playOffline") => Some(LoginAction::Finish),
            _ => None,
        }
    }

    pub fn key_down(&mut self, key: Key, now: f64) -> Option<LoginAction> {
        let repeat = !self.held.insert(key);
        if !self.dialogs.is_open() {
            // `onBackButton() {}`: the login has no way back.
            return None;
        }
        let ctrl = self.held.contains(&Key::Ctrl);
        let shift = self.held.contains(&Key::Shift);
        if self
            .dialogs
            .edit_key(key, ctrl, shift, &mut self.clipboard, now)
            || repeat
        {
            return None;
        }
        let answer = self.dialogs.key_down(key)?;
        self.on_answer(answer, now)
    }

    pub fn key_up(&mut self, key: Key) {
        self.held.remove(&key);
    }

    pub fn text_input(&mut self, text: &str, now: f64) {
        self.dialogs.text_input(text, now);
    }

    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        self.mouse = Some(pos);
        self.dialogs.mouse_move(canvas, pos, now);
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
    }

    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        self.dialogs.mouse_down(canvas, pos, now);
    }

    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<LoginAction> {
        let answer = self.dialogs.mouse_up(canvas, pos, now)?;
        self.on_answer(answer, now)
    }

    pub fn draw(&self, canvas: &mut Canvas, now: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        canvas.fill(
            S,
            Rect::new(0.0, 0.0, ui.w, ui.h),
            if self.dark { PAGE_DARK } else { PAGE_LIGHT },
        );
        // `.loadingImage`: fills the state, `loading.svg` at 4rem in its
        // middle.
        let size = r(4.0);
        draw_spinner(
            canvas,
            Rect::new((ui.w - size) / 2.0, (ui.h - size) / 2.0, size, size),
            now as f32,
            1.0,
        );
        // `.loadingStatus`: `bottom: 3rem`, plain text.
        text_line(
            canvas,
            &t("global.loggingIn"),
            ui.w / 2.0,
            ui.h - r(3.0) - r(1.7),
            r(1.7),
            r(1.3),
            false,
            if self.dark {
                Rgba::hex(0x848a9b)
            } else {
                Rgba::hex(0xaaaaaa)
            },
            Align::Center,
        );
        // `.prefab_GameHint`: `bottom: 6rem`, between 2rem margins.
        let hint = self.hint.replace("<b>", "").replace("</b>", "");
        let lines = wrap(canvas, &hint, r(1.6), false, ui.w - r(4.0));
        let top = ui.h - r(6.0) - lines.len() as f32 * r(2.1);
        let color = if self.dark {
            Rgba::hex(0xd8dae0)
        } else {
            Rgba::hex(0x666666)
        };
        for (i, line) in lines.iter().enumerate() {
            text_line(
                canvas,
                line,
                ui.w / 2.0,
                top + i as f32 * r(2.1),
                r(2.1),
                r(1.6),
                false,
                color,
                Align::Center,
            );
        }
        self.dialogs.draw(canvas, self.mouse, now);
    }
}

// ---- puzzle menu -------------------------------------------------------------

/// `navigation`: the root categories and their children.
const NAVIGATION: [(&str, &[&str]); 4] = [
    (
        "categories",
        &[
            "official",
            "top-rated",
            "trending",
            "trending-weekly",
            "new",
        ],
    ),
    ("difficulties", &["easy", "medium", "hard"]),
    ("account", &["mine", "completed"]),
    ("search", &["search"]),
];

const SEARCH_DIFFICULTIES: [&str; 4] = ["any", "easy", "medium", "hard"];
const SEARCH_DURATIONS: [&str; 4] = ["any", "short", "medium", "long"];

/// `lastSearchOptions`, with the selects as indices.
#[derive(Debug, Clone, PartialEq)]
struct SearchOptions {
    search_term: String,
    difficulty: usize,
    duration: usize,
    include_completed: bool,
}

/// `lastCategory`, kept while the app runs.
static LAST_CATEGORY: Mutex<&str> = Mutex::new("official");
static LAST_SEARCH: Mutex<SearchOptions> = Mutex::new(SearchOptions {
    search_term: String::new(),
    difficulty: 0,
    duration: 0,
    include_completed: false,
});

/// What the puzzle menu asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum PuzzleMenuAction {
    /// `onBackButton`: the main menu.
    Back,
    /// `startLoadedPuzzle(puzzle, nextPuzzles)`.
    Play(Box<PuzzleFull>, Vec<i64>),
    /// `createNewPuzzle`: the editor.
    Create,
}

/// A request in flight, and what its answer is for.
#[derive(Debug)]
enum Op {
    List,
    Search,
    /// `playPuzzle(id, nextPuzzles)`.
    Download {
        id: i64,
        next: Option<Vec<i64>>,
    },
    /// `apiDownloadPuzzleByKey` from the load form.
    DownloadKey,
    Delete(i64),
}

/// What `#mainContainer` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Nothing,
    /// `.loader`: "Loading...".
    Loader,
    /// The rendered puzzles (or `.empty`).
    Puzzles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    /// The header's `h1` (back button and title).
    Back,
    Load,
    Create,
    Root(usize),
    Sub(usize),
    SearchInput,
    Select(usize),
    SelectOption(usize, usize),
    IncludeCompleted,
    Submit,
    Puzzle(usize),
    Delete(usize),
    ScrollThumb,
}

/// Whether a target has a click detector (`trackClicks`): it plays the
/// click on touchdown, presses to 98% and cancels when the pointer leaves.
fn tracked(t: Target) -> bool {
    matches!(
        t,
        Target::Back
            | Target::Load
            | Target::Create
            | Target::Root(_)
            | Target::Sub(_)
            | Target::Puzzle(_)
            | Target::Delete(_)
    )
}

/// The search form's parts.
struct FormLayout {
    rect: Rect,
    input: Rect,
    selects: [Rect; 2],
    check: Rect,
    /// The `<label>` (box and text).
    label: Rect,
    label_text_x: f32,
    submit: Rect,
}

struct Layout {
    back: Rect,
    h1: Rect,
    title_x: f32,
    title_top: f32,
    load: Rect,
    create: Rect,
    content: Rect,
    roots: Vec<Rect>,
    subs: Vec<Rect>,
    form: Option<FormLayout>,
    /// `.puzzles`, the scrolled box.
    puzzles: Rect,
    grid_x: f32,
    cols: usize,
    col_w: f32,
    scrollbar: Rect,
}

pub struct PuzzleMenuScreen {
    pub dialogs: Dialogs,
    dark: bool,
    loading: bool,
    active_category: &'static str,
    active_root: Option<usize>,
    /// The `.subCategories` buttons, and whether it holds the search form.
    sub_buttons: Vec<&'static str>,
    search_form: bool,
    content: Content,
    puzzles: Vec<PuzzleMeta>,
    /// Deleted puzzles' elements, removed (`this.puzzles` keeps them).
    removed: HashSet<i64>,
    /// When the puzzles were rendered: their 0.12 s fade-in.
    rendered_at: f64,
    pending: Vec<(Op, Pending)>,
    scroll: f32,
    scroll_drag: Option<(f32, f32)>,
    search_input: TextInput,
    open_select: Option<usize>,
    hovered: Option<Target>,
    pressed: Option<Option<Target>>,
    /// The buttons' eased hovers.
    fx: crate::press::Fx<Target>,
    pub mouse: Option<[f32; 2]>,
    held: HashSet<Key>,
    clipboard: Option<crate::clipboard::Clipboard>,
}

impl PuzzleMenuScreen {
    /// `onEnter(payload)`: the queue to continue (`continueQueue`) and an
    /// error to show (`error`, a puzzle that didn't load).
    pub fn new(
        dark: bool,
        continue_queue: Vec<i64>,
        error: Option<(String, String)>,
        now: f64,
    ) -> PuzzleMenuScreen {
        let mut dialogs = Dialogs::default();
        dialogs.dark = dark;
        let search_term = LAST_SEARCH.lock().unwrap().search_term.clone();
        let mut screen = PuzzleMenuScreen {
            dialogs,
            dark,
            loading: false,
            active_category: "",
            active_root: None,
            sub_buttons: Vec::new(),
            search_form: false,
            content: Content::Nothing,
            puzzles: Vec::new(),
            removed: HashSet::new(),
            rendered_at: now,
            pending: Vec::new(),
            scroll: 0.0,
            scroll_drag: None,
            search_input: TextInput::new(&search_term, now),
            open_select: None,
            hovered: None,
            pressed: None,
            fx: Default::default(),
            mouse: None,
            held: HashSet::new(),
            clipboard: None,
        };
        if let Some((&first, rest)) = continue_queue.split_first() {
            screen.play_puzzle(first, Some(rest.to_vec()), now);
        }
        let last = *LAST_CATEGORY.lock().unwrap();
        let root = NAVIGATION
            .iter()
            .position(|(_, children)| children.contains(&last))
            .unwrap_or(0);
        screen.select_root_category(root, Some(last), now);
        if let Some((title, desc)) = error {
            screen
                .dialogs
                .show_warning(Purpose::Info, &title, &desc, &["ok:good"], now);
        }
        screen
    }

    pub fn active_category(&self) -> &'static str {
        self.active_category
    }

    /// The puzzles shown, in order.
    pub fn shown_puzzles(&self) -> Vec<&PuzzleMeta> {
        if self.content != Content::Puzzles {
            return Vec::new();
        }
        self.puzzles
            .iter()
            .filter(|p| !self.removed.contains(&p.id))
            .collect()
    }

    /// Whether `.loader` shows.
    pub fn is_loading(&self) -> bool {
        self.content == Content::Loader
    }

    /// `selectCategory(category)`.
    fn select_category(&mut self, category: &'static str, now: f64) {
        *LAST_CATEGORY.lock().unwrap() = category;
        if category == self.active_category || self.loading {
            return;
        }
        self.loading = true;
        self.active_category = category;
        self.content = Content::Nothing;
        self.scroll = 0.0;
        if category == "search" {
            self.loading = false;
            self.start_search(now);
            return;
        }
        self.content = Content::Loader;
        self.pending.push((Op::List, api::list_puzzles(category)));
    }

    /// `selectRootCategory(rootCategory, category)`.
    fn select_root_category(&mut self, root: usize, category: Option<&'static str>, now: f64) {
        let (root_id, children) = NAVIGATION[root];
        let sub = category.unwrap_or(children[0]);
        if self.loading || self.active_category == sub {
            return;
        }
        self.active_root = Some(root);
        self.sub_buttons = if children.len() > 1 {
            children.to_vec()
        } else {
            Vec::new()
        };
        self.search_form = root_id == "search";
        self.open_select = None;
        self.search_input.focused = false;
        self.select_category(sub, now);
    }

    /// `startSearch()`.
    fn start_search(&mut self, _now: f64) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.content = Content::Loader;
        self.scroll = 0.0;
        let o = LAST_SEARCH.lock().unwrap().clone();
        self.pending.push((
            Op::Search,
            api::search_puzzles(
                &o.search_term,
                SEARCH_DIFFICULTIES[o.difficulty],
                SEARCH_DURATIONS[o.duration],
                o.include_completed,
            ),
        ));
    }

    /// `renderPuzzles(puzzles)`.
    fn render_puzzles(&mut self, puzzles: Vec<PuzzleMeta>, now: f64) {
        self.puzzles = puzzles;
        self.removed.clear();
        self.content = Content::Puzzles;
        self.rendered_at = now;
        self.scroll = 0.0;
    }

    /// `playPuzzle(puzzleId, nextPuzzles)`.
    fn play_puzzle(&mut self, id: i64, next: Option<Vec<i64>>, now: f64) {
        self.dialogs.show_loading("", now);
        self.pending.push((
            Op::Download { id, next },
            api::download_puzzle(&id.to_string()),
        ));
    }

    /// `loadPuzzle()`: the short key form.
    fn load_puzzle(&mut self, now: f64) {
        let form = Form::new(Vec::new(), "", None, "", Validator::ShortKeyOrCommand, now);
        self.dialogs.show_form(
            Purpose::LoadPuzzleKey,
            &t("dialogs.puzzleLoadShortKey.title"),
            &t("dialogs.puzzleLoadShortKey.desc"),
            form,
            &["ok:good:enter"],
            true,
            now,
        );
    }

    /// `createNewPuzzle(force)`.
    fn create_new_puzzle(&mut self, force: bool, now: f64) -> Option<PuzzleMenuAction> {
        if !force && !api::is_logged_in() {
            self.dialogs.show_warning(
                Purpose::PuzzleCreateOffline,
                &t("dialogs.puzzleCreateOffline.title"),
                &t("dialogs.puzzleCreateOffline.desc"),
                &["cancel:good", "continue:bad"],
                now,
            );
            return None;
        }
        Some(PuzzleMenuAction::Create)
    }

    /// `asyncChannel`: settles the requests that have answered.
    pub fn frame(&mut self, now: f64) -> Option<PuzzleMenuAction> {
        let mut action = None;
        let mut i = 0;
        while i < self.pending.len() {
            let Some(result) = self.pending[i].1.poll() else {
                i += 1;
                continue;
            };
            let (op, _) = self.pending.remove(i);
            if let Some(a) = self.on_result(op, result, now) {
                action = action.or(Some(a));
            }
        }
        action
    }

    fn on_result(
        &mut self,
        op: Op,
        result: Result<Value, String>,
        now: f64,
    ) -> Option<PuzzleMenuAction> {
        match op {
            Op::List | Op::Search => {
                match result {
                    Ok(value) => {
                        let puzzles = match value {
                            Value::Array(items) => items
                                .iter()
                                .filter_map(|v| PuzzleMeta::from_value(v).ok())
                                .collect(),
                            _ => Vec::new(),
                        };
                        self.render_puzzles(puzzles, now);
                    }
                    Err(e) => {
                        self.dialogs.show_warning(
                            Purpose::Info,
                            &t("dialogs.puzzleLoadFailed.title"),
                            &format!("{} {e}", t("dialogs.puzzleLoadFailed.desc")),
                            &["ok:good"],
                            now,
                        );
                        self.render_puzzles(Vec::new(), now);
                    }
                }
                self.loading = false;
                None
            }
            Op::Download { .. } | Op::DownloadKey => {
                self.dialogs.close_loading();
                let value = match result {
                    Ok(v) => v,
                    Err(e) => {
                        self.dialogs.show_warning(
                            Purpose::Info,
                            &t("dialogs.puzzleDownloadError.title"),
                            &format!("{} {e}", t("dialogs.puzzleDownloadError.desc")),
                            &["ok:good"],
                            now,
                        );
                        return None;
                    }
                };
                let next = match op {
                    Op::Download { id, next } => next
                        .unwrap_or_else(|| {
                            self.puzzles
                                .iter()
                                .filter(|p| !p.completed)
                                .map(|p| p.id)
                                .collect()
                        })
                        .into_iter()
                        .filter(|n| *n != id)
                        .collect(),
                    _ => Vec::new(),
                };
                match PuzzleFull::from_value(&value) {
                    Ok(puzzle) => Some(PuzzleMenuAction::Play(Box::new(puzzle), next)),
                    // The game mode's `loadPuzzle` would fail on it and come
                    // back here with `puzzleLoadError`.
                    Err(e) => {
                        self.dialogs.show_warning(
                            Purpose::Info,
                            &t("dialogs.puzzleLoadError.title"),
                            &format!("{} {e}", t("dialogs.puzzleLoadError.desc")),
                            &["ok:good"],
                            now,
                        );
                        None
                    }
                }
            }
            Op::Delete(id) => {
                match result {
                    Ok(_) => {
                        self.removed.insert(id);
                    }
                    Err(e) => self.dialogs.show_warning(
                        Purpose::Info,
                        &t("global.error"),
                        &e,
                        &["ok:good"],
                        now,
                    ),
                }
                self.dialogs.close_loading();
                None
            }
        }
    }

    fn on_answer(&mut self, answer: Answer, now: f64) -> Option<PuzzleMenuAction> {
        match (answer.purpose, answer.button) {
            (Purpose::PuzzleCreateOffline, "continue") => self.create_new_puzzle(true, now),
            (Purpose::PuzzleDelete(id), "delete") => {
                self.dialogs.show_loading("", now);
                self.pending.push((Op::Delete(id), api::delete_puzzle(id)));
                None
            }
            (Purpose::LoadPuzzleKey, "ok") => {
                let key = self.dialogs.answered_text.take().unwrap_or_default();
                if key == "/apikey" {
                    // `alert(...)`.
                    let text = format!(
                        "Your api key is: {}",
                        api::token().unwrap_or_else(|| "null".into())
                    );
                    self.dialogs
                        .show_custom(Purpose::Info, "", &text, &["ok:good"], now);
                    return None;
                }
                self.dialogs.show_loading("", now);
                self.pending
                    .push((Op::DownloadKey, api::download_puzzle(&key)));
                None
            }
            _ => None,
        }
    }

    // ---- layout ------------------------------------------------------------

    fn layout(&self, canvas: &Canvas, ui: &Ui) -> Layout {
        let r = |v: f32| ui.r(v);
        let pad = r(3.2);
        let back = Rect::new(pad - r(0.5), pad, r(3.0), r(3.0));
        let title_x = pad + r(3.5);
        let title_w = canvas.measure(S, &t("puzzleMenu.title").to_uppercase(), r(2.5), false);
        let h1 = Rect::new(back.x, pad, title_x + title_w - back.x, r(3.0));
        let title_top = pad + (r(3.0) - r(2.4)) / 2.0;
        // `.actions`: two `.styledButton`s (`padding: 0.3rem 1rem`,
        // button text) with the whitespace between them, right-aligned and
        // centered on the header's row.
        let button_w =
            |label: &str| canvas.measure(S, &label.to_uppercase(), r(1.4), false) + r(2.0);
        let create_w = button_w(&format!("+ {}", t("puzzleMenu.createPuzzle")));
        let load_w = button_w(&t("puzzleMenu.loadPuzzle"));
        let top = pad + (r(3.0) - r(2.4)) / 2.0;
        let create = Rect::new(ui.w - pad - create_w, top, create_w, r(2.4));
        let space = canvas.measure(S, " ", r(1.0), false);
        let load = Rect::new(create.x - r(0.5) - space - load_w, top, load_w, r(2.4));

        let content_top = pad + r(3.0) + r(2.0);
        let content = Rect::new(pad, content_top, ui.w - 2.0 * pad, ui.h - content_top - pad);
        let inner = Rect::new(
            content.x + r(1.0),
            content.y + r(1.0),
            content.w - r(2.0),
            content.h - r(2.0),
        );
        // `.categories`: equal columns 0.2rem apart, `padding-right: 1rem`.
        let row = |n: usize, y: f32, h: f32| -> Vec<Rect> {
            let avail = inner.w - r(1.0);
            let w = (avail - r(0.2) * (n as f32 - 1.0)) / n as f32;
            (0..n)
                .map(|i| Rect::new(inner.x + i as f32 * (w + r(0.2)), y, w, h))
                .collect()
        };
        let roots = row(NAVIGATION.len(), inner.y, r(4.1));
        let mut y = inner.y + r(4.1) + r(0.5);
        let subs = if self.sub_buttons.is_empty() {
            Vec::new()
        } else {
            let subs = row(self.sub_buttons.len(), y, r(2.3));
            y += r(2.3);
            subs
        };
        let form = self.search_form.then(|| {
            let rect = Rect::new(inner.x, y, inner.w - r(1.0), r(4.8));
            y += r(4.8);
            self.form_layout(canvas, ui, rect)
        });
        y += r(0.5);
        let puzzles = Rect::new(inner.x, y + r(1.0), inner.w, inner.y + inner.h - y - r(1.0));
        let bar = r(0.6).round();
        let scrollbar = Rect::new(puzzles.x + puzzles.w - bar, puzzles.y, bar, puzzles.h);
        // `repeat(auto-fit, minmax(24rem, 1fr))` with `0.7rem` gaps, inside
        // `padding-right: 0.4rem` and the scrollbar.
        let grid_w = puzzles.w - r(0.4) - bar;
        let cols = (((grid_w + r(0.7)) / (r(24.0) + r(0.7))).floor() as usize).max(1);
        let col_w = (grid_w - r(0.7) * (cols as f32 - 1.0)) / cols as f32;
        Layout {
            back,
            h1,
            title_x,
            title_top,
            load,
            create,
            content,
            roots,
            subs,
            form,
            puzzles,
            grid_x: puzzles.x,
            cols,
            col_w,
            scrollbar,
        }
    }

    /// `.searchForm`: a wrapping flex row with `padding: 0.5rem`; the text
    /// box grows into the room the others leave.
    fn form_layout(&self, canvas: &Canvas, ui: &Ui, rect: Rect) -> FormLayout {
        let r = |v: f32| ui.r(v);
        let cy = rect.y + rect.h / 2.0;
        // A `<select>`: its widest option, `padding: 0.7rem 1rem` and the
        // arrow.
        let select_w = |options: &[&str], group: &str| {
            options
                .iter()
                .map(|o| {
                    canvas.measure(
                        S,
                        &t(&format!("puzzleMenu.search.{group}.{o}")),
                        r(1.3),
                        false,
                    )
                })
                .fold(0.0, f32::max)
                + r(2.0)
                + r(1.3)
        };
        let sel_w = [
            select_w(&SEARCH_DIFFICULTIES, "difficulties"),
            select_w(&SEARCH_DURATIONS, "durations"),
        ];
        let label_text_w = canvas.measure(
            S,
            &t("puzzleMenu.search.includeCompleted").to_uppercase(),
            r(1.3),
            false,
        );
        let label_w = r(1.5) + r(0.5) + label_text_w;
        let submit_w = canvas.measure(
            S,
            &t("puzzleMenu.search.action").to_uppercase(),
            r(1.4),
            false,
        ) + r(2.0);
        let fixed = sel_w[0] + sel_w[1] + r(1.0) + r(2.0) + label_w + r(1.0) + submit_w;
        let input_w = (rect.w - r(1.0) - fixed).max(r(5.0));
        let mut x = rect.x + r(0.5);
        let input = Rect::new(x, cy - r(1.55), input_w, r(3.1));
        x += input_w + r(0.5);
        let s0 = Rect::new(x, cy - r(1.55), sel_w[0], r(3.1));
        x += sel_w[0] + r(0.5);
        let s1 = Rect::new(x, cy - r(1.55), sel_w[1], r(3.1));
        x += sel_w[1] + r(2.0);
        let label = Rect::new(x, cy - r(0.85), label_w, r(1.7));
        let check = Rect::new(x, cy - r(0.75), r(1.5), r(1.5));
        let label_text_x = x + r(2.0);
        x += label_w + r(1.0);
        let submit = Rect::new(x, cy - r(1.5), submit_w, r(3.0));
        FormLayout {
            rect,
            input,
            selects: [s0, s1],
            check,
            label,
            label_text_x,
            submit,
        }
    }

    /// The box of the `k`th shown puzzle.
    fn card(&self, ui: &Ui, l: &Layout, k: usize) -> Rect {
        let (col, row) = (k % l.cols, k / l.cols);
        Rect::new(
            l.grid_x + col as f32 * (l.col_w + ui.r(0.7)),
            l.puzzles.y - self.scroll + row as f32 * ui.r(6.5 + 0.7),
            l.col_w,
            ui.r(6.5),
        )
    }

    fn content_height(&self, ui: &Ui, l: &Layout) -> f32 {
        let n = self.shown_puzzles().len();
        if n == 0 {
            return 0.0;
        }
        let rows = n.div_ceil(l.cols) as f32;
        rows * ui.r(6.5) + (rows - 1.0) * ui.r(0.7)
    }

    fn max_scroll(&self, ui: &Ui, l: &Layout) -> f32 {
        (self.content_height(ui, l) - l.puzzles.h).max(0.0)
    }

    fn thumb(&self, ui: &Ui, l: &Layout) -> Option<Rect> {
        let content = self.content_height(ui, l);
        if content <= l.puzzles.h + 0.5 {
            return None;
        }
        let h = (l.puzzles.h * l.puzzles.h / content).max(ui.r(2.0));
        let max = content - l.puzzles.h;
        let y = l.puzzles.y + (l.puzzles.h - h) * (self.scroll / max);
        Some(Rect::new(l.scrollbar.x, y, l.scrollbar.w, h))
    }

    /// The `index`th option of the open select's popup.
    fn option_rect(&self, ui: &Ui, l: &Layout, select: usize, index: usize) -> Option<Rect> {
        let s = l.form.as_ref()?.selects[select];
        Some(Rect::new(
            s.x,
            s.y + s.h + index as f32 * ui.r(2.0),
            s.w,
            ui.r(2.0),
        ))
    }

    fn target_at(&self, canvas: &Canvas, pos: [f32; 2]) -> Option<Target> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let hit = |r: &Rect| r.contains(pos[0], pos[1]);
        if let Some(s) = self.open_select {
            for i in 0..4 {
                if self.option_rect(&ui, &l, s, i).is_some_and(|r| hit(&r)) {
                    return Some(Target::SelectOption(s, i));
                }
            }
        }
        if hit(&l.back) || hit(&l.h1) {
            return Some(Target::Back);
        }
        if hit(&l.load) {
            return Some(Target::Load);
        }
        if hit(&l.create) {
            return Some(Target::Create);
        }
        if let Some(i) = l.roots.iter().position(hit) {
            return Some(Target::Root(i));
        }
        if let Some(i) = l.subs.iter().position(hit) {
            return Some(Target::Sub(i));
        }
        if let Some(f) = &l.form {
            if hit(&f.input) {
                return Some(Target::SearchInput);
            }
            if let Some(i) = f.selects.iter().position(hit) {
                return Some(Target::Select(i));
            }
            if hit(&f.label) {
                return Some(Target::IncludeCompleted);
            }
            if hit(&f.submit) {
                return Some(Target::Submit);
            }
        }
        if self.thumb(&ui, &l).is_some_and(|t| hit(&t)) {
            return Some(Target::ScrollThumb);
        }
        if hit(&l.puzzles) && self.content == Content::Puzzles {
            let mine = self.active_category == "mine";
            for (k, p) in self.shown_puzzles().iter().enumerate() {
                let card = self.card(&ui, &l, k);
                if !hit(&card) {
                    continue;
                }
                let index = self.puzzles.iter().position(|q| q.id == p.id)?;
                if mine && hit(&delete_rect(&ui, card)) {
                    return Some(Target::Delete(index));
                }
                return Some(Target::Puzzle(index));
            }
        }
        None
    }

    /// A part's box, for tests and tools: `back`, `load`, `create`,
    /// `root:<i>`, `sub:<i>`, `search`, `select:<i>`, `option:<i>`,
    /// `completed`, `submit`, `puzzle:<i>` and `delete:<i>` (by the
    /// puzzle's place among those shown).
    pub fn rect(&self, canvas: &Canvas, name: &str) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let (kind, index) = match name.split_once(':') {
            Some((k, i)) => (k, i.parse::<usize>().ok()?),
            None => (name, 0),
        };
        match kind {
            "back" => Some(l.back),
            "load" => Some(l.load),
            "create" => Some(l.create),
            "root" => l.roots.get(index).copied(),
            "sub" => l.subs.get(index).copied(),
            "search" => l.form.map(|f| f.input),
            "select" => l.form.and_then(|f| f.selects.get(index).copied()),
            "option" => self.option_rect(&ui, &l, self.open_select?, index),
            "completed" => l.form.map(|f| f.label),
            "submit" => l.form.map(|f| f.submit),
            "puzzle" => (index < self.shown_puzzles().len()).then(|| self.card(&ui, &l, index)),
            "delete" => (index < self.shown_puzzles().len() && self.active_category == "mine")
                .then(|| delete_rect(&ui, self.card(&ui, &l, index))),
            _ => None,
        }
    }

    // ---- input -------------------------------------------------------------

    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        self.mouse = Some(pos);
        if let Some((y0, s0)) = self.scroll_drag {
            let ui = Ui::new(canvas.camera.viewport);
            let l = self.layout(canvas, &ui);
            if let Some(t) = self.thumb(&ui, &l) {
                let max = self.max_scroll(&ui, &l);
                let travel = l.puzzles.h - t.h;
                if travel > 0.0 {
                    self.scroll = (s0 + (pos[1] - y0) * max / travel).clamp(0.0, max);
                }
            }
            return;
        }
        if self.dialogs.is_open() {
            self.dialogs.mouse_move(canvas, pos, now);
            self.hovered = None;
        } else {
            self.hovered = self.target_at(canvas, pos);
        }
        // CE's click detectors cancel a press when the pointer leaves the
        // element: no click, even if it comes back before the release.
        // The search form's native submit button doesn't.
        if let Some(Some(p)) = self.pressed
            && tracked(p)
            && self.hovered != Some(p)
        {
            self.pressed = None;
        }
    }

    pub fn mouse_left(&mut self) {
        self.mouse = None;
        self.hovered = None;
        if matches!(self.pressed, Some(Some(p)) if tracked(p)) {
            self.pressed = None;
        }
    }

    pub fn mouse_down(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        button: MouseButton,
        now: f64,
    ) -> Option<PuzzleMenuAction> {
        if button != MouseButton::Left {
            return None;
        }
        if self.dialogs.is_open() {
            self.dialogs.mouse_down(canvas, pos, now);
            return None;
        }
        let target = self.target_at(canvas, pos);
        // An open select's popup takes the press: an option sets it, a
        // press anywhere else only closes it.
        if let Some(s) = self.open_select.take() {
            if let Some(Target::SelectOption(_, i)) = target {
                let mut o = LAST_SEARCH.lock().unwrap();
                if s == 0 {
                    o.difficulty = i;
                } else {
                    o.duration = i;
                }
            }
            return None;
        }
        self.search_input.focused = target == Some(Target::SearchInput);
        match target {
            Some(Target::ScrollThumb) => {
                self.scroll_drag = Some((pos[1], self.scroll));
                return None;
            }
            Some(Target::SearchInput) => {
                self.search_input.moved_at = now;
            }
            Some(Target::Select(i)) => {
                // A `<select>` opens its popup on the press.
                self.open_select = Some(i);
                return None;
            }
            Some(
                Target::Back
                | Target::Load
                | Target::Create
                | Target::Root(_)
                | Target::Sub(_)
                | Target::Puzzle(_)
                | Target::Delete(_),
            ) => audio::play(Sound::UiClick),
            _ => {}
        }
        self.pressed = Some(target);
        None
    }

    pub fn mouse_up(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        now: f64,
    ) -> Option<PuzzleMenuAction> {
        if self.scroll_drag.take().is_some() {
            self.hovered = self.target_at(canvas, pos);
            return None;
        }
        if self.dialogs.is_open() {
            let answer = self.dialogs.mouse_up(canvas, pos, now)?;
            return self.on_answer(answer, now);
        }
        let pressed = self.pressed.take()??;
        if self.target_at(canvas, pos) != Some(pressed) {
            return None;
        }
        self.click(pressed, now)
    }

    fn click(&mut self, target: Target, now: f64) -> Option<PuzzleMenuAction> {
        match target {
            Target::Back => return Some(PuzzleMenuAction::Back),
            Target::Load => self.load_puzzle(now),
            Target::Create => return self.create_new_puzzle(false, now),
            Target::Root(i) => self.select_root_category(i, None, now),
            Target::Sub(i) => {
                if let Some(&c) = self.sub_buttons.get(i) {
                    self.select_category(c, now);
                }
            }
            Target::IncludeCompleted => {
                let mut o = LAST_SEARCH.lock().unwrap();
                o.include_completed = !o.include_completed;
            }
            Target::Submit => self.start_search(now),
            Target::Puzzle(i) => {
                let id = self.puzzles[i].id;
                self.play_puzzle(id, None, now);
            }
            Target::Delete(i) => {
                // `tryDeletePuzzle(puzzle)`.
                let p = &self.puzzles[i];
                let desc = t("dialogs.puzzleDelete.desc").replace("<title>", &p.title);
                self.dialogs.show_warning(
                    Purpose::PuzzleDelete(p.id),
                    &t("dialogs.puzzleDelete.title"),
                    &desc,
                    &["delete:bad", "cancel:good"],
                    now,
                );
            }
            Target::SearchInput
            | Target::Select(_)
            | Target::SelectOption(..)
            | Target::ScrollThumb => {}
        }
        None
    }

    pub fn wheel(&mut self, canvas: &Canvas, pos: [f32; 2], dy: f64) {
        if self.dialogs.is_open() || self.open_select.is_some() {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        if l.puzzles.contains(pos[0], pos[1]) {
            let max = self.max_scroll(&ui, &l);
            self.scroll = (self.scroll + dy as f32).clamp(0.0, max);
        }
    }

    pub fn key_down(&mut self, key: Key, now: f64) -> Option<PuzzleMenuAction> {
        let repeat = !self.held.insert(key);
        let ctrl = self.held.contains(&Key::Ctrl);
        let shift = self.held.contains(&Key::Shift);
        if self.dialogs.is_open() {
            if self
                .dialogs
                .edit_key(key, ctrl, shift, &mut self.clipboard, now)
                || repeat
            {
                return None;
            }
            let answer = self.dialogs.key_down(key)?;
            return self.on_answer(answer, now);
        }
        if self.open_select.is_some() {
            if key == Key::Escape {
                self.open_select = None;
            }
            return None;
        }
        if self.search_input.focused && key != Key::Escape {
            if key == Key::Enter {
                // The form's submit.
                if !repeat {
                    self.start_search(now);
                }
                return None;
            }
            if ctrl && matches!(key, Key::Char('C' | 'X' | 'V')) {
                if self.clipboard.is_none() {
                    self.clipboard = crate::clipboard::Clipboard::new().ok();
                }
                if key == Key::Char('V') {
                    if let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                        self.search_input.insert(&text, now);
                    }
                } else {
                    let selected = self.search_input.selected_text().to_string();
                    if !selected.is_empty() {
                        if let Some(c) = &mut self.clipboard {
                            let _ = c.set_text(selected);
                        }
                        if key == Key::Char('X') {
                            self.search_input.insert("", now);
                        }
                    }
                }
            } else {
                self.search_input.key(key, ctrl, shift, now);
            }
            self.sync_search_term();
            return None;
        }
        (key == Key::Escape && !repeat).then_some(PuzzleMenuAction::Back)
    }

    pub fn key_up(&mut self, key: Key) {
        self.held.remove(&key);
    }

    pub fn text_input(&mut self, text: &str, now: f64) {
        if self.dialogs.text_input(text, now) {
            return;
        }
        if self.search_input.focused && !self.dialogs.is_open() {
            self.search_input.insert(text, now);
            self.sync_search_term();
        }
    }

    /// The search box's `input` event.
    fn sync_search_term(&mut self) {
        LAST_SEARCH.lock().unwrap().search_term = self.search_input.value.trim().to_string();
    }

    // ---- drawing -----------------------------------------------------------

    pub fn draw(&self, canvas: &mut Canvas, now: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let l = self.layout(canvas, &ui);
        let dark = self.dark;
        let dpr = canvas.dpr;
        let px = |v: f32| (v * dpr).round().max(1.0) as u32;
        let mouse = self
            .mouse
            .filter(|_| !self.dialogs.is_open() && self.scroll_drag.is_none());
        let hover = |t: Target| mouse.is_some() && self.hovered == Some(t);
        let held = |t: Target| !self.dialogs.is_open() && self.pressed == Some(Some(t));
        // `.styledButton`: `opacity` eased over 0.12s.
        let fx = |t: Target| {
            self.fx
                .get(&t, hover(t), held(t), crate::press::Timing::STYLED, now)
        };
        canvas.fill(
            S,
            Rect::new(0.0, 0.0, ui.w, ui.h),
            if dark { PAGE_DARK } else { PAGE_LIGHT },
        );

        // The header. Its click detector is on the whole `h1`.
        let header_start = canvas.list.len();
        let icon = l.back.w * 0.7;
        if let Some(img) = canvas
            .assets
            .ui_image("icons/state_back_button.png", px(icon), px(icon))
        {
            let (cx, cy) = l.back.center();
            let start = canvas.list.len();
            canvas.sprite(
                S,
                &img,
                Rect::new(cx - icon / 2.0, cy - icon / 2.0, icon, icon),
                Rgba::WHITE,
            );
            if dark {
                canvas.list.invert_from(start);
            }
        }
        text_line(
            canvas,
            &t("puzzleMenu.title").to_uppercase(),
            l.title_x,
            l.title_top,
            r(2.4),
            r(2.5),
            false,
            if dark { TITLE_DARK } else { TITLE_LIGHT },
            Align::Left,
        );
        if held(Target::Back) {
            crate::press::scale_drawn(canvas, header_start, l.h1, 0.98);
        }
        let header_button = |canvas: &mut Canvas, rect: Rect, label: &str, bg: Rgba, t: Target| {
            let fx = fx(t);
            let a = fx.hover_mix(1.0, 0.9);
            let start = canvas.list.len();
            canvas.rounded_rect(S, rect, r(0.48), bg.with_alpha(a));
            text_line(
                canvas,
                &label.to_uppercase(),
                rect.x + rect.w / 2.0,
                rect.y + r(0.3),
                r(1.8),
                r(1.4),
                false,
                Rgba::WHITE.with_alpha(a),
                Align::Center,
            );
            if held(t) {
                crate::press::scale_drawn(canvas, start, rect, 0.98);
            }
        };
        header_button(
            canvas,
            l.load,
            &t("puzzleMenu.loadPuzzle"),
            BLUE,
            Target::Load,
        );
        header_button(
            canvas,
            l.create,
            &format!("+ {}", t("puzzleMenu.createPuzzle")),
            GREEN,
            Target::Create,
        );

        // `.content`.
        let content_bg = if dark { DARK_CONTROLS } else { Rgba::WHITE };
        canvas.rounded_rect(S, l.content, r(0.6), content_bg);

        // The categories: `border-radius: 0` but on the row's ends.
        let category = |canvas: &mut Canvas,
                        rect: Rect,
                        label: &str,
                        first: bool,
                        last: bool,
                        active: bool,
                        target: Target,
                        root: bool| {
            let (bg, fg) = if active {
                (BLUE, Rgba::WHITE)
            } else if dark {
                (ACCENT_DARK, DARK_LABEL)
            } else {
                (ACCENT_BRIGHT, ACCENT_DARK)
            };
            // `opacity: 0.9` on hover, eased over 0.12s, over the box's
            // background (`opacity: 1 !important` while active).
            let a = if active {
                1.0
            } else {
                fx(target).hover_mix(1.0, 0.9)
            };
            let bg = mix(bg, content_bg, a);
            let fg = mix(fg, content_bg, a);
            let start = canvas.list.len();
            canvas.rounded_rect_corners(S, rect, r(0.6), [first, last, last, first], bg);
            let (line, size) = if root {
                (r(2.1), r(1.6))
            } else {
                (r(1.7), r(1.3))
            };
            let pad_top = if root { r(1.0) } else { r(0.3) };
            text_line(
                canvas,
                &label.to_uppercase(),
                rect.x + rect.w / 2.0,
                rect.y + pad_top,
                line,
                size,
                false,
                fg,
                Align::Center,
            );
            if held(target) {
                crate::press::scale_drawn(canvas, start, rect, 0.98);
            }
        };
        for (i, rect) in l.roots.iter().enumerate() {
            category(
                canvas,
                *rect,
                &t(&format!("puzzleMenu.categories.{}", NAVIGATION[i].0)),
                i == 0,
                i == NAVIGATION.len() - 1,
                self.active_root == Some(i),
                Target::Root(i),
                true,
            );
        }
        for (i, rect) in l.subs.iter().enumerate() {
            let c = self.sub_buttons[i];
            category(
                canvas,
                *rect,
                &t(&format!("puzzleMenu.categories.{c}")),
                i == 0,
                i == self.sub_buttons.len() - 1,
                self.active_category == c,
                Target::Sub(i),
                false,
            );
        }
        if let Some(f) = &l.form {
            let submit = fx(Target::Submit).hover_mix(1.0, 0.9);
            self.draw_search_form(canvas, &ui, f, submit, now);
        }

        // `.puzzles`.
        let old_clip = canvas.list.clip;
        canvas.list.clip = Some(l.puzzles);
        let text = if dark { TEXT_DARK } else { TEXT_LIGHT };
        match self.content {
            Content::Nothing => {}
            Content::Loader => {
                centered_note(canvas, &ui, &l, &format!("{}...", t("global.loading")));
            }
            Content::Puzzles => {
                let shown = self.shown_puzzles();
                if shown.is_empty() {
                    centered_note(canvas, &ui, &l, &t("puzzleMenu.noPuzzles"));
                }
                let fade = crate::dialogs::ease_in_out(((now - self.rendered_at) / 0.12) as f32);
                for (k, p) in shown.iter().enumerate() {
                    let card = self.card(&ui, &l, k);
                    if card.y > l.puzzles.y + l.puzzles.h || card.y + card.h < l.puzzles.y {
                        continue;
                    }
                    let index = self.puzzles.iter().position(|q| q.id == p.id).unwrap_or(0);
                    let hovered = hover(Target::Puzzle(index)) || hover(Target::Delete(index));
                    let pressed = (held(Target::Puzzle(index)), held(Target::Delete(index)));
                    self.draw_card(canvas, &ui, card, p, hovered, pressed, text, fade);
                }
            }
        }
        canvas.list.clip = old_clip;
        // `overflow-y: scroll`: the track always, the thumb on overflow.
        canvas.fill(S, l.scrollbar, SCROLL_TRACK);
        if let Some(t) = self.thumb(&ui, &l) {
            let hot = self.scroll_drag.is_some() || mouse.is_some_and(|m| t.contains(m[0], m[1]));
            canvas.rounded_rect(
                S,
                t,
                (t.w / 2.0).min(r(0.6)),
                if hot {
                    SCROLL_THUMB_HOVER
                } else {
                    SCROLL_THUMB
                },
            );
        }

        // An open select's popup.
        if let (Some(s), Some(_)) = (self.open_select, &l.form) {
            let (options, group) = if s == 0 {
                (&SEARCH_DIFFICULTIES, "difficulties")
            } else {
                (&SEARCH_DURATIONS, "durations")
            };
            let chosen = {
                let o = LAST_SEARCH.lock().unwrap();
                if s == 0 { o.difficulty } else { o.duration }
            };
            let first = self.option_rect(&ui, &l, s, 0).expect("a form");
            let all = Rect::new(first.x, first.y, first.w, first.h * options.len() as f32);
            canvas.fill(
                S,
                Rect::new(all.x - 1.0, all.y - 1.0, all.w + 2.0, all.h + 2.0),
                CHECK_BORDER,
            );
            canvas.fill(S, all, Rgba::WHITE);
            for (i, o) in options.iter().enumerate() {
                let row = self.option_rect(&ui, &l, s, i).expect("a form");
                let hot = mouse.is_some_and(|m| row.contains(m[0], m[1]))
                    || (mouse.is_none_or(|m| !all.contains(m[0], m[1])) && i == chosen);
                if hot {
                    canvas.fill(S, row, POPUP_HOVER);
                }
                text_line(
                    canvas,
                    &t(&format!("puzzleMenu.search.{group}.{o}")),
                    row.x + r(1.0),
                    row.y + (row.h - r(1.7)) / 2.0,
                    r(1.7),
                    r(1.3),
                    false,
                    if hot { Rgba::WHITE } else { FORM_TEXT },
                    Align::Left,
                );
            }
        }

        self.dialogs.draw(canvas, self.mouse, now);
    }

    fn draw_search_form(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        f: &FormLayout,
        submit_opacity: f32,
        now: f64,
    ) {
        let r = |v: f32| ui.r(v);
        let o = LAST_SEARCH.lock().unwrap().clone();
        let dark = self.dark;
        canvas.rounded_rect(
            S,
            f.rect,
            r(0.6),
            if dark { ACCENT_DARK } else { ACCENT_BRIGHT },
        );
        // `input.search`: white (its 3D box shadow's color), `#333` text,
        // `padding: 0.5rem 1rem`.
        canvas.rounded_rect(S, f.input, r(0.6), Rgba::WHITE);
        let input = &self.search_input;
        let text_x = f.input.x + r(1.0);
        let text_top = f.input.y + r(0.5);
        let old_clip = canvas.list.clip;
        canvas.list.clip = Some(Rect::new(
            f.input.x + r(1.0),
            f.input.y,
            f.input.w - r(2.0),
            f.input.h,
        ));
        if input.value.is_empty() {
            text_line(
                canvas,
                &t("puzzleMenu.search.placeholder"),
                text_x,
                text_top,
                r(2.1),
                r(1.6),
                false,
                PLACEHOLDER,
                Align::Left,
            );
        } else {
            text_line(
                canvas,
                &input.value,
                text_x,
                text_top,
                r(2.1),
                r(1.6),
                false,
                FORM_TEXT,
                Align::Left,
            );
        }
        if input.focused && ((now - input.moved_at) / 0.5) as i64 % 2 == 0 {
            let before: String = input.value.chars().take(input.caret).collect();
            let x = text_x + canvas.measure(S, &before, r(1.6), false);
            canvas.fill(S, Rect::new(x, text_top + r(0.25), 1.0, r(1.6)), FORM_TEXT);
        }
        canvas.list.clip = old_clip;
        // The selects.
        for (i, rect) in f.selects.iter().enumerate() {
            canvas.rounded_rect(S, *rect, r(0.6), Rgba::WHITE);
            let label = if i == 0 {
                t(&format!(
                    "puzzleMenu.search.difficulties.{}",
                    SEARCH_DIFFICULTIES[o.difficulty]
                ))
            } else {
                t(&format!(
                    "puzzleMenu.search.durations.{}",
                    SEARCH_DURATIONS[o.duration]
                ))
            };
            text_line(
                canvas,
                &label,
                rect.x + r(1.0),
                rect.y + r(0.7),
                r(1.7),
                r(1.3),
                false,
                FORM_TEXT,
                Align::Left,
            );
            // The menulist arrow.
            let (ax, ay) = (rect.x + rect.w - r(1.0) - r(0.4), rect.y + rect.h / 2.0);
            let s = r(0.3);
            for k in 0..(s.ceil() as i32 + 1) {
                let w = (s - k as f32).max(0.0) * 2.0;
                canvas.fill(
                    S,
                    Rect::new(ax - w / 2.0, ay - s / 2.0 + k as f32, w, 1.0),
                    FORM_TEXT,
                );
            }
        }
        // `.filterCompleted`: the checkbox and its uppercase text.
        let c = f.check;
        if o.include_completed {
            canvas.rounded_rect(S, c, r(0.2), CHECK_ON);
            // The tick: two strokes, stamped along their length.
            let stroke = (c.w * 0.14).max(1.5);
            let points = [(0.22, 0.52), (0.42, 0.72), (0.78, 0.3)];
            for seg in points.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let len = ((b.0 - a.0) * c.w).hypot((b.1 - a.1) * c.h);
                let steps = (len * 2.0).ceil() as i32;
                for k in 0..=steps {
                    let f = k as f32 / steps as f32;
                    let x = c.x + (a.0 + (b.0 - a.0) * f) * c.w;
                    let y = c.y + (a.1 + (b.1 - a.1) * f) * c.h;
                    canvas.fill(
                        S,
                        Rect::new(x - stroke / 2.0, y - stroke / 2.0, stroke, stroke),
                        Rgba::WHITE,
                    );
                }
            }
        } else {
            canvas.rounded_rect(S, c, r(0.2), CHECK_BORDER);
            canvas.rounded_rect(
                S,
                Rect::new(c.x + 1.0, c.y + 1.0, c.w - 2.0, c.h - 2.0),
                r(0.15),
                Rgba::WHITE,
            );
        }
        text_line(
            canvas,
            &t("puzzleMenu.search.includeCompleted").to_uppercase(),
            f.label_text_x,
            f.label.y,
            r(1.7),
            r(1.3),
            false,
            if dark { DARK_LABEL } else { FORM_TEXT },
            Align::Left,
        );
        // The submit button: `padding: 0.7rem 1rem 0.5rem`.
        let a = submit_opacity;
        canvas.rounded_rect(S, f.submit, r(0.48), BLUE.with_alpha(a));
        text_line(
            canvas,
            &t("puzzleMenu.search.action").to_uppercase(),
            f.submit.x + f.submit.w / 2.0,
            f.submit.y + r(0.7),
            r(1.8),
            r(1.4),
            false,
            Rgba::WHITE.with_alpha(a),
            Align::Center,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_card(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        card: Rect,
        p: &PuzzleMeta,
        hovered: bool,
        (pressed, delete_pressed): (bool, bool),
        text: Rgba,
        fade: f32,
    ) {
        // `.pressed`: `animation: none`, so a press ends the fade-in.
        let fade = if pressed { 1.0 } else { fade };
        let card_start = canvas.list.len();
        let r = |v: f32| ui.r(v);
        let dark = self.dark;
        let dpr = canvas.dpr;
        let px = move |v: f32| (v * dpr).round().max(1.0) as u32;
        let category = self.active_category;
        let completed = category != "mine" && p.completed;
        let bg = match (dark, completed, hovered) {
            (true, true, _) => Rgba::from_rgba(0, 0, 0, 0.05),
            (true, false, _) => Rgba::from_rgba(0, 0, 10, 0.2),
            (false, true, _) => Rgba::hex(0xfafafa),
            (false, false, true) => Rgba::hex(0xf0f0f8),
            (false, false, false) => Rgba::hex(0xf3f3f8),
        };
        canvas.rounded_rect(S, card, r(0.6), bg.with_alpha(bg.0[3] * fade));
        // `.completed > *: opacity 0.3`.
        let a = fade * if completed { 0.3 } else { 1.0 };
        let col2 = card.x + r(6.0);
        let col2_w = card.x + card.w - r(0.5) - col2;
        if !p.title.is_empty() {
            let title = ellipsize(canvas, &p.title, r(1.3), col2_w - r(1.0));
            text_line(
                canvas,
                &title,
                col2 + r(0.5),
                card.y + r(0.6),
                r(1.7),
                r(1.3),
                false,
                text.with_alpha(a),
                Align::Left,
            );
        }
        if !p.author.is_empty() && !matches!(category, "official" | "mine") {
            let author = ellipsize(canvas, &format!("by {}", p.author), r(1.0), col2_w - r(1.0));
            text_line(
                canvas,
                &author,
                col2 + r(0.5),
                card.y + r(2.1),
                r(1.3),
                r(1.0),
                false,
                ACCENT_DARK.with_alpha(a),
                Align::Left,
            );
        }
        // `.icon`: the shape at 4.5rem in the first column.
        if let Ok(shape) = Shape::parse(&p.short_key) {
            canvas.item(
                S,
                &Item::Shape(shape),
                card.x + r(1.0) + r(2.25),
                card.y + r(0.5) + r(2.75),
                r(4.5),
                a,
            );
        }
        // `.stats`, right-aligned at the bottom: difficulty, downloads,
        // likes.
        let mut items: Vec<StatItem> = Vec::new();
        if !matches!(category, "official" | "easy" | "medium" | "hard") {
            let (key, color) = match p.difficulty {
                None => ("unknown", Rgba::hex(0x888888)),
                Some(d) if d < 0.2 => ("easy", GREEN),
                Some(d) if d > 0.6 => ("hard", RED),
                Some(_) => ("medium", ORANGE),
            };
            items.push((
                t(&format!("puzzleMenu.difficulties.{key}")).to_uppercase(),
                color,
                None,
                0.0,
                r(0.3),
            ));
        }
        let ink = if dark { Rgba::WHITE } else { Rgba::BLACK };
        if category == "mine" {
            items.push((
                number_to_string(p.downloads),
                ink,
                Some(("icons/puzzle_plays.png", r(0.2), r(0.25), r(0.8))),
                r(1.2),
                r(0.5),
            ));
        }
        items.push((
            format_big_number_full(p.likes.max(0.0) as u64),
            ink,
            Some(("icons/puzzle_upvotes.png", r(0.2), r(0.24), r(0.9))),
            r(1.4),
            0.0,
        ));
        let top = card.y + r(4.6) + (r(1.4) - r(1.3)) / 2.0;
        let mut x = card.x + card.w - r(0.5);
        for (label, color, icon, pad_left, margin_right) in items.into_iter().rev() {
            x -= margin_right;
            let w = canvas.measure(S, &label, r(1.0), false);
            x -= w;
            text_line(
                canvas,
                &label,
                x,
                top,
                r(1.3),
                r(1.0),
                false,
                color.with_alpha(0.7 * a),
                Align::Left,
            );
            x -= pad_left;
            if let Some((rel, ix, iy, size)) = icon {
                let img = if dark {
                    canvas.assets.ui_image_inverted(rel, px(size), px(size))
                } else {
                    canvas.assets.ui_image(rel, px(size), px(size))
                };
                if let Some(img) = img {
                    canvas.sprite(
                        S,
                        &img,
                        Rect::new(x + ix, top + iy, size, size),
                        Rgba::WHITE.with_alpha(0.7 * a),
                    );
                }
            }
        }
        if completed {
            // `::after`: the indicator, `top: 1rem; right: 1rem`, 3rem.
            let rel = if dark {
                "icons/puzzle_complete_indicator_inverse.png"
            } else {
                "icons/puzzle_complete_indicator.png"
            };
            if let Some(img) = canvas.assets.ui_image(rel, px(r(3.0)), px(r(3.0))) {
                canvas.sprite(
                    S,
                    &img,
                    Rect::new(card.x + card.w - r(4.0), card.y + r(1.0), r(3.0), r(3.0)),
                    Rgba::WHITE.with_alpha(0.1 * fade),
                );
            }
        }
        if category == "mine" {
            let d = delete_rect(ui, card);
            let size = d.w * 0.7;
            let img = if dark {
                canvas
                    .assets
                    .ui_image_inverted("icons/delete.png", px(size), px(size))
            } else {
                canvas
                    .assets
                    .ui_image("icons/delete.png", px(size), px(size))
            };
            if let Some(img) = img {
                let (cx, cy) = d.center();
                canvas.sprite(
                    S,
                    &img,
                    Rect::new(cx - size / 2.0, cy - size / 2.0, size, size),
                    Rgba::WHITE.with_alpha(0.7 * fade),
                );
                if delete_pressed {
                    crate::press::scale_drawn(canvas, canvas.list.len() - 1, d, 0.98);
                }
            }
        }
        if pressed {
            crate::press::scale_drawn(canvas, card_start, card, 0.98);
        }
    }
}

/// `button.delete`: `top: 0.5rem; right: 0.5rem`, 2rem square.
/// A card's stat: its text, color, icon (sprite, gap, top, size), left
/// padding and right margin.
type StatItem = (
    String,
    Rgba,
    Option<(&'static str, f32, f32, f32)>,
    f32,
    f32,
);

fn delete_rect(ui: &Ui, card: Rect) -> Rect {
    Rect::new(
        card.x + card.w - ui.r(2.5),
        card.y + ui.r(0.5),
        ui.r(2.0),
        ui.r(2.0),
    )
}

/// `.loader` and `.empty`: centered in `.puzzles`, in the page's 1rem
/// text.
fn centered_note(canvas: &mut Canvas, ui: &Ui, l: &Layout, text: &str) {
    text_line(
        canvas,
        text,
        l.puzzles.x + l.puzzles.w / 2.0,
        l.puzzles.y + (l.puzzles.h - ui.r(1.3)) / 2.0,
        ui.r(1.3),
        ui.r(1.0),
        false,
        ACCENT_DARK,
        Align::Center,
    );
}

/// `a` drawn at opacity `k` over the opaque `under`.
fn mix(a: Rgba, under: Rgba, k: f32) -> Rgba {
    let c = |i: usize| a.0[i] * k + under.0[i] * (1.0 - k);
    Rgba([c(0), c(1), c(2), 1.0])
}

/// `white-space: nowrap; text-overflow: ellipsis` in `max_w`.
fn ellipsize(canvas: &Canvas, text: &str, size: f32, max_w: f32) -> String {
    if canvas.measure(S, text, size, false) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (0..chars.len()).rev() {
        let s: String = chars[..n].iter().chain(std::iter::once(&'…')).collect();
        if canvas.measure(S, &s, size, false) <= max_w {
            return s;
        }
    }
    "…".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tip_is_shown_once_before_any_repeats() {
        let n = tips().len();
        assert!(n > 10);
        let mut seen = HashSet::new();
        for _ in 0..n {
            assert!(seen.insert(random_hint()));
        }
    }

    fn meta(id: i64, completed: bool, difficulty: &str) -> String {
        format!(
            r#"{{"id":{id},"shortKey":"CuCuCuCu","likes":1234,"downloads":56,"completions":2,"difficulty":{difficulty},"averageTime":null,"title":"puzzle {id}","author":"someone","completed":{completed}}}"#
        )
    }

    fn list(items: &[String]) -> Value {
        shapez_sim::save::json::parse(&format!("[{}]", items.join(","))).unwrap()
    }

    #[test]
    fn a_listed_puzzle_plays_with_the_unfinished_ones_queued_after_it() {
        let mut m = PuzzleMenuScreen::new(false, Vec::new(), None, 0.0);
        m.pending.clear();
        m.loading = false;
        let items = [
            meta(1, false, "0.1"),
            meta(2, true, "0.5"),
            meta(3, false, "null"),
        ];
        assert_eq!(m.on_result(Op::List, Ok(list(&items)), 0.0), None);
        assert_eq!(m.shown_puzzles().len(), 3);
        let full = shapez_sim::save::json::parse(&format!(
            r#"{{"meta":{},"game":{{"version":1,"bounds":{{"w":5,"h":4}},"buildings":[],"excludedBuildings":[]}}}}"#,
            meta(3, false, "null")
        ))
        .unwrap();
        // `playPuzzle(3)`: the queue is the unfinished puzzles but 3.
        let action = m.on_result(Op::Download { id: 3, next: None }, Ok(full.clone()), 0.0);
        let Some(PuzzleMenuAction::Play(p, next)) = action else {
            panic!("{action:?}");
        };
        assert_eq!(p.meta.id, 3);
        assert_eq!(next, vec![1]);
        // `continueQueue`: the given queue, minus the puzzle itself.
        let action = m.on_result(
            Op::Download {
                id: 3,
                next: Some(vec![3, 9, 8]),
            },
            Ok(full),
            0.0,
        );
        assert!(matches!(action, Some(PuzzleMenuAction::Play(_, n)) if n == vec![9, 8]));
        // A download that fails shows `puzzleDownloadError`.
        let action = m.on_result(Op::Download { id: 4, next: None }, Err("x".into()), 0.0);
        assert_eq!(action, None);
        assert!(m.dialogs.is_open());
    }

    #[test]
    fn puzzle_cards_show_what_each_category_shows() {
        use shapez_render::assets::Assets;
        use shapez_render::camera::Camera;
        use shapez_render::canvas::{log_text, take_text_log};
        use shapez_render::draw::DrawList;
        let mut assets = Assets::load_default().unwrap();
        let mut draw_list = DrawList::default();
        let items = [
            meta(1, false, "0.1"),
            meta(2, true, "0.7"),
            meta(3, false, "null"),
        ];
        let mut drawn = |category: &'static str| {
            let mut m = PuzzleMenuScreen::new(false, Vec::new(), None, 0.0);
            m.pending.clear();
            m.loading = false;
            m.active_category = category;
            m.on_result(Op::List, Ok(list(&items)), 0.0);
            let mut canvas = Canvas::new(
                &mut draw_list,
                &mut assets,
                Camera::new([1280.0, 720.0]),
                1.0,
            );
            log_text();
            m.draw(&mut canvas, 1.0);
            let text = take_text_log();
            let deletes = m.rect(&canvas, "delete:0").is_some();
            (text, deletes)
        };
        let (text, deletes) = drawn("top-rated");
        assert!(text.contains(&"puzzle 1".to_string()));
        assert!(text.contains(&"by someone".to_string()));
        assert!(
            text.contains(&"1,234".to_string()) || text.contains(&"1 234".to_string()),
            "{text:?}"
        );
        for d in ["easy", "hard", "unknown"] {
            let label = t(&format!("puzzleMenu.difficulties.{d}")).to_uppercase();
            assert!(text.contains(&label), "{label}");
        }
        assert!(!text.contains(&"56".to_string()));
        assert!(!deletes);
        // Official: no author, no difficulty.
        let (text, _) = drawn("official");
        assert!(!text.contains(&"by someone".to_string()));
        assert!(!text.contains(&t("puzzleMenu.difficulties.easy").to_uppercase()));
        // Mine: the downloads and the delete buttons, no author.
        let (text, deletes) = drawn("mine");
        assert!(text.contains(&"56".to_string()));
        assert!(!text.contains(&"by someone".to_string()));
        assert!(deletes);
    }

    #[test]
    fn the_categories_match_upstream() {
        assert_eq!(NAVIGATION[0].1[0], "official");
        for (root, children) in NAVIGATION {
            assert!(has(&format!("puzzleMenu.categories.{root}")));
            for c in children {
                assert!(has(&format!("puzzleMenu.categories.{c}")), "{c}");
            }
        }
    }
}
