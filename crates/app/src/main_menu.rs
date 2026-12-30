//! `MainMenuState` (`states/main_menu.js`, `css/states/main_menu.scss`):
//! the screen the game opens on. The blurred background video, the logo,
//! the social links and the top-right buttons, the play/continue box with
//! the savegame list, the puzzle DLC box and the footer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use shapez_render::bg_video::BgVideo;
use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::image::Image;
use shapez_render::text::Align;
use shapez_render::translations;
use shapez_save::file::SavegameMetadata;
use shapez_save::store::SaveStore;

use crate::audio::{self, Sound};
use crate::dialogs::{Dialogs, Form, Purpose, Validator};
use crate::hud::{
    BODY_TEXT, FROST_BLUR_REM, FROST_CARD_ALPHA, FROST_PANEL_ALPHA, FROST_SHADOW, GREEN, S, Ui,
    layout_unit, text_line, wrap,
};
use crate::input::Key;

/// `#bbc2cf`: the state's background under the video.
const BACKGROUND: Rgba = Rgba::hex(0xbbc2cf);
/// `$darkModeGameBackground`: the dark theme's state background.
const DARK_BACKGROUND: Rgba = Rgba::hex(0x535866);
/// `$darkModeControlsBackground`, then 5% darker and 10% lighter.
const DARK_CONTROLS: Rgba = Rgba::from_rgba(72, 76, 88, 1.0);
const DARK_ROW: Rgba = Rgba::from_rgba(61, 64, 74, 1.0);
const DARK_RESUME: Rgba = Rgba::from_rgba(95, 100, 116, 1.0);
/// `$colorBlueBright`: a plain `.styledButton`.
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
/// `$modsColor`.
const MODS: Rgba = Rgba::from_rgba(214, 60, 228, 1.0);
/// The continue button's hover color: `$colorGreenBright` 4% darker.
const GREEN_HOVER: Rgba = Rgba::from_rgba(88, 181, 92, 1.0);
/// `#44484a`: the resume button.
const DARK: Rgba = Rgba::hex(0x44484a);
/// The social links' label color.
const LINK_TEXT: Rgba = Rgba::from_rgba(57, 55, 71, 1.0);
/// The puzzle DLC's play button and its text.
const PUZZLE_GREEN: Rgba = Rgba::hex(0x47c599);
const PUZZLE_TEXT: Rgba = Rgba::hex(0x111215);
/// CSS transitions on hover: `0.12s ease-in-out`.
const HOVER_SECONDS: f64 = 0.12;
/// `videoElement.playbackRate`.
const VIDEO_RATE: f64 = 0.9;
/// `.fullscreenBackgroundVideo.loaded` opacity.
const VIDEO_OPACITY: f32 = 0.4;
/// The extra blur over the video, in rem.
const BACKDROP_BLUR_REM: f32 = 0.6;

/// `THIRDPARTY_URLS` and the other links.
pub const URL_PATREON: &str = "https://www.patreon.com/tobsprgames";
pub const URL_GITHUB: &str = "https://github.com/tobspr-games/shapez.io";
pub const URL_DISCORD: &str = "https://discord.gg/HN7EVzV";
pub const URL_REDDIT: &str = "https://www.reddit.com/r/shapezio";
pub const URL_TRANSLATE: &str =
    "https://github.com/tobspr-games/shapez.io/blob/master/translations";
pub const URL_TOBSPR: &str = "https://tobspr.io";
/// This port's own source, linked from the footer's unofficial-port note.
pub const URL_PORT_SOURCE: &str = "https://github.com/bybrooklyn/shapez.rs";
/// The footer note that says this isn't the official game (not translated).
pub const PORT_NOTE: &str = "Unofficial Rust port - Source code";

/// The social links, left to right: label, logo, `background-size`, the
/// logo's vertical `background-position` (%), link.
const SOCIAL: [(&str, &str, f32, f32, &str); 4] = [
    (
        "Patreon",
        "res/ui/main_menu/patreon.svg",
        0.60,
        0.5,
        URL_PATREON,
    ),
    (
        "GitHub",
        "res/ui/main_menu/github.svg",
        0.66,
        0.48,
        URL_GITHUB,
    ),
    (
        "Discord",
        "res/ui/main_menu/discord.svg",
        0.66,
        0.5,
        URL_DISCORD,
    ),
    (
        "Reddit",
        "res/ui/main_menu/reddit.svg",
        0.85,
        0.5,
        URL_REDDIT,
    ),
];

/// Upstream's strings, in the current language.
mod t {
    use shapez_render::translations::t;
    pub fn play() -> String {
        t("mainMenu.play")
    }
    pub fn r#continue() -> String {
        t("mainMenu.continue")
    }
    pub fn new_game() -> String {
        t("mainMenu.newGame")
    }
    pub fn import() -> String {
        t("mainMenu.importSavegame")
    }
    pub fn mods() -> String {
        t("mods.title")
    }
    pub fn help_translate() -> String {
        t("mainMenu.helpTranslate")
    }
    pub fn changelog() -> String {
        t("changelog.title")
    }
    pub fn no_savegames() -> String {
        t("mainMenu.noActiveSavegames")
    }
    pub fn level() -> String {
        t("mainMenu.savegameLevel")
    }
    pub fn level_unknown() -> String {
        t("mainMenu.savegameLevelUnknown")
    }
    pub fn unnamed() -> String {
        t("mainMenu.savegameUnnamed")
    }
    pub fn delete_title() -> String {
        t("dialogs.confirmSavegameDelete.title")
    }
    pub fn delete_text() -> String {
        t("dialogs.confirmSavegameDelete.text")
    }
    pub fn delete_error_title() -> String {
        t("dialogs.savegameDeletionError.title")
    }
    pub fn delete_error_text() -> String {
        t("dialogs.savegameDeletionError.text")
    }
    pub fn load_failure_title() -> String {
        t("dialogs.gameLoadFailure.title")
    }
    pub fn load_failure_text() -> String {
        t("dialogs.gameLoadFailure.text")
    }
    pub fn rename_title() -> String {
        t("dialogs.renameSavegame.title")
    }
    pub fn rename_desc() -> String {
        t("dialogs.renameSavegame.desc")
    }
    pub fn import_success_title() -> String {
        t("dialogs.importSavegameSuccess.title")
    }
    pub fn import_success_text() -> String {
        t("dialogs.importSavegameSuccess.text")
    }
    pub fn import_error_title() -> String {
        t("dialogs.importSavegameError.title")
    }
    pub fn import_error_text() -> String {
        t("dialogs.importSavegameError.text")
    }
    pub fn puzzle_title() -> String {
        t("dialogs.puzzlePlayRegularRecommendation.title")
    }
    pub fn puzzle_text() -> String {
        t("dialogs.puzzlePlayRegularRecommendation.desc")
    }
}

/// `formatSecondsToTimeAgo`.
pub fn time_ago(secs: f64) -> String {
    let seconds = secs.floor() as i64;
    let minutes = seconds.div_euclid(60);
    let hours = minutes.div_euclid(60);
    let days = hours.div_euclid(24);
    let (one, many, x) = if seconds < 60 {
        ("oneSecondAgo", "xSecondsAgo", seconds)
    } else if minutes < 60 {
        ("oneMinuteAgo", "xMinutesAgo", minutes)
    } else if hours < 24 {
        ("oneHourAgo", "xHoursAgo", hours)
    } else {
        ("oneDayAgo", "xDaysAgo", days)
    };
    let tr = |key: &str| shapez_render::translations::t(&format!("global.time.{key}"));
    if x == 1 {
        tr(one)
    } else {
        tr(many).replace("<x>", &x.to_string())
    }
}

/// What the main menu asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    /// `onPlayButtonClicked`: a new savegame.
    NewGame,
    /// `resumeGame` (and `onContinueButtonClicked` with the newest one).
    Resume(String),
    /// `onSettingsButtonClicked`.
    Settings,
    /// `onExitAppButtonClicked` and the back button.
    Exit,
    /// `openExternalLink`.
    OpenUrl(&'static str),
    /// `onModsClicked`: the mods state, which goes back to the menu.
    Mods,
    /// A language picked in the language chooser: stored, then the app
    /// restarts in it.
    Language(String),
    /// `requestImportSavegame`: the "open file" dialog for a `.bin`.
    Import,
    /// `downloadGame`: the "save file" dialog for a savegame's file.
    Download { filename: String, bytes: Vec<u8> },
    /// `onChangelogClicked`.
    Changelog,
    /// `onPuzzleModeButtonClicked` past its recommendation: the login, then
    /// the puzzle menu.
    Puzzle,
}

/// Something on the menu that can be hovered or clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Social(usize),
    Language,
    Settings,
    Exit,
    /// The big button: play, or continue when there are savegames.
    Main,
    Import,
    NewGame,
    Mods,
    Rename(usize),
    Download(usize),
    Delete(usize),
    Resume(usize),
    Puzzle,
    Changelog,
    HelpTranslate,
    PortNote,
    Tobspr,
}

/// A CSS transition between two values.
#[derive(Debug, Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    at: f64,
}

impl Fade {
    fn get(&self, now: f64) -> f32 {
        let k = (((now - self.at) / HOVER_SECONDS) as f32).clamp(0.0, 1.0);
        let e = crate::dialogs::ease_in_out(k);
        self.from + (self.to - self.from) * e
    }
}

/// Where everything is, for one window size and savegame count.
#[derive(Debug, Clone)]
struct Layout {
    logo: Rect,
    social: [Rect; 4],
    /// Whether the social links show their labels (wide windows; narrow
    /// ones move them into the footer without labels).
    social_labels: bool,
    language: Rect,
    settings: Rect,
    exit: Rect,
    container: Rect,
    buttons_area: Rect,
    main: Rect,
    /// Import, new game (with savegames) and mods.
    outer: Vec<(Target, Rect)>,
    /// The savegame list's visible box, and the height of all its rows.
    list: Rect,
    list_content: f32,
    /// The "no savegames" text box.
    none: Rect,
    puzzle: Rect,
    puzzle_play: Rect,
    changelog: Rect,
    help_translate: Rect,
    /// The unofficial-port note, a link to this port's source.
    port_note: Rect,
    tobspr: Rect,
}

pub struct MainMenu {
    /// Shared with the thread that opens a save while the menu fades out.
    pub store: Arc<SaveStore>,
    pub dialogs: Dialogs,
    video: std::cell::RefCell<BgVideo>,
    /// Real time the video started at: when the menu was entered, or when
    /// the browser had fetched the video.
    video_from: std::cell::Cell<f64>,
    /// Real time the menu was entered at.
    entered_at: f64,
    /// The target under a press.
    pressed: Option<Option<Target>>,
    fades: HashMap<Target, Fade>,
    /// Each button's press-down, eased where its CSS eases `transform`.
    press_fx: crate::press::Fx<Target>,
    hovered: Option<Target>,
    /// How far the savegame list is scrolled.
    scroll: f32,
    /// The savegame a delete dialog is asking about.
    pending_delete: Option<String>,
    /// The savegame the rename dialog names.
    pending_rename: Option<String>,
    /// Keys held down (for the rename box's Ctrl and Shift, and repeats).
    held: HashSet<Key>,
    clipboard: Option<crate::clipboard::Clipboard>,
    pub mouse: Option<[f32; 2]>,
    /// The dark theme (`html[data-theme=dark]`).
    pub dark: bool,
    /// The language setting, for the language button's flag and chooser.
    pub language: String,
    /// Whether the menu has the exit button (and Escape leaves): not in a
    /// browser, as upstream's browser build had none (`G_IS_STANDALONE`) and
    /// its `exitApp` did nothing. There, leaving stopped the game and left
    /// the page frozen.
    pub exit_button: bool,
}

impl MainMenu {
    /// Follows the theme setting, the dialogs too.
    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        self.dialogs.dark = dark;
    }

    pub fn new(store: SaveStore, now: f64) -> MainMenu {
        MainMenu {
            store: Arc::new(store),
            dialogs: Dialogs::default(),
            video: BgVideo::new().into(),
            video_from: now.into(),
            entered_at: now,
            pressed: None,
            fades: HashMap::new(),
            press_fx: Default::default(),
            hovered: None,
            scroll: 0.0,
            pending_delete: None,
            pending_rename: None,
            held: HashSet::new(),
            clipboard: None,
            mouse: None,
            dark: false,
            language: "en".to_string(),
            exit_button: !cfg!(target_arch = "wasm32"),
        }
    }

    /// The store, to change it: nothing does while a save is being opened
    /// (input waits for the fade).
    fn store_mut(&mut self) -> &mut SaveStore {
        Arc::get_mut(&mut self.store).expect("no save is being opened")
    }

    /// The store back from the menu, once nothing else reads it.
    pub fn into_store(self) -> SaveStore {
        Arc::into_inner(self.store).expect("no save is being opened")
    }

    /// `getSavegamesMetaData()`.
    pub fn games(&self) -> &[SavegameMetadata] {
        self.store.savegames()
    }

    fn layout(&self, canvas: &Canvas, ui: &Ui) -> Layout {
        let r = |v: f32| ui.r(v);
        let (w, h) = (ui.w, ui.h);
        let games = self.games();
        let n = games.len();
        // `grid-template-rows: 9.5rem 1fr 10rem`.
        let row1 = r(9.5);
        let row3 = r(10.0);
        let row2 = (h - row1 - row3).max(0.0);
        // `.logo img`: 710 x 180 CSS px at a third, where 10 px are 1rem.
        let (logo_w, logo_h) = (r(71.0 / 3.0), r(6.0));
        let logo = Rect::new(
            (w - logo_w) / 2.0 - r(0.8),
            (row1 - logo_h) / 2.0,
            logo_w,
            logo_h,
        );
        // `.topButtons`: 2.5rem from the corner, 3.5rem buttons 0.9rem apart.
        let b = r(3.5);
        let exit = Rect::new(w - r(2.5) - b, r(2.5), b, b);
        let settings_x = if self.exit_button {
            exit.x - r(0.9) - b
        } else {
            exit.x
        };
        let settings = Rect::new(settings_x, r(2.5), b, b);
        let language = Rect::new(settings.x - r(0.9) - b, r(2.5), b, b);
        // The footer: `padding: 1.5rem 2.5rem 1.5rem 2rem`, `gap: 3rem`.
        // Below an aspect ratio of 1.46 the social links join it.
        let social_labels = w / h > 1460.0 / 1000.0;
        let footer_h = if social_labels { r(5.0) } else { r(6.5) };
        let footer_top = h - footer_h;
        let footer_mid = footer_top + footer_h / 2.0;
        let social: [Rect; 4] = if social_labels {
            std::array::from_fn(|i| Rect::new(r(2.5) + i as f32 * (b + r(0.9)), r(2.5), b, b))
        } else {
            std::array::from_fn(|i| {
                Rect::new(r(2.0) + i as f32 * (b + r(0.9)), footer_mid - b / 2.0, b, b)
            })
        };
        let mut x = if social_labels {
            r(2.0)
        } else {
            social[3].x + b + r(3.0)
        };
        // `.footerGrow > a`: SuperSmallText with 0.2rem padding, 1.5rem apart.
        let link_h = r(1.3) + r(0.4);
        let link = |x: f32, text: &str| {
            let tw = canvas.measure(S, text, r(1.0), false);
            Rect::new(x, footer_mid - link_h / 2.0, tw + r(0.4), link_h)
        };
        let changelog = link(x, &t::changelog());
        x = changelog.x + changelog.w + r(1.5);
        let help_translate = link(x, &t::help_translate());
        x = help_translate.x + help_translate.w + r(1.5);
        let port_note = link(x, PORT_NOTE);
        // `.author img`: 6rem wide, 82 x 25 at 0.8 (2rem tall as laid out).
        let tobspr = Rect::new(w - r(2.5) - r(6.0), footer_mid - r(1.0), r(6.0), r(2.0));

        // `.mainWrapper`: 29rem and the side column (the 25rem puzzle box)
        // 2rem apart, centered, 1.5rem below the top of the middle row.
        let wrapper_w = r(29.0) + r(2.0) + r(25.0);
        let x0 = (w - wrapper_w) / 2.0;
        // The buttons row: the big button beside a column of 2 or 3.
        let outer_ids: Vec<(Target, String, Rgba)> = if n > 0 {
            vec![
                (Target::Import, t::import(), BLUE),
                (Target::NewGame, t::new_game(), BLUE),
                (Target::Mods, t::mods(), MODS),
            ]
        } else {
            vec![
                (Target::Import, t::import(), BLUE),
                (Target::Mods, t::mods(), MODS),
            ]
        };
        // Blink lays these out in 1/64 px (`LayoutUnit`): the padding, the
        // line and the gaps each floored, which moves the list below by a
        // fraction that decides the pixel row its text lands on.
        let ob_h = layout_unit(r(0.6)) + layout_unit(r(1.8));
        let outer_h =
            outer_ids.len() as f32 * ob_h + (outer_ids.len() as f32 - 1.0) * layout_unit(r(0.5));
        let (main_font, main_line) = self.main_font(ui);
        let main_natural = r(3.0) + main_line;
        let row_h = outer_h.max(main_natural);
        // `grid-template-columns: auto auto`: each column's widest content,
        // the space left shared out equally.
        let main_text = self.main_label().to_uppercase();
        let main_max = spaced_width(canvas, &main_text, main_font, 0.1 * main_font) + r(2.0);
        let outer_max = outer_ids
            .iter()
            .map(|(_, label, _)| canvas.measure(S, &label.to_uppercase(), r(1.4), false))
            .fold(0.0, f32::max)
            + r(1.2);
        let avail = r(29.0) - r(2.0) - r(1.0);
        let extra = ((avail - main_max - outer_max) / 2.0).max(0.0);
        let main_w = main_max + extra;
        let outer_w = outer_max + extra;
        let buttons_h = r(2.0) + row_h;
        // The savegame list: rows of 0.5rem padding around a name line and
        // a level line (the 1.5rem delete button sets its height), 0.5rem
        // apart, at most 15rem tall; the mount is at least 15rem.
        let row = r(1.0) + r(1.7) + r(0.1) + r(1.5);
        let list_content = if n > 0 {
            n as f32 * row + (n as f32 - 1.0) * r(0.5)
        } else {
            0.0
        };
        let list_h = list_content.min(r(15.0));
        let mount_h = (r(2.0) + list_h).max(r(15.0));
        let container_h = buttons_h + mount_h;
        let content_h = r(1.5) + container_h.max(r(11.8));
        let top = row1 + ((row2 - content_h) / 2.0).max(0.0) + r(1.5);
        let container = Rect::new(x0, top, r(29.0), container_h);
        let buttons_area = Rect::new(x0, top, r(29.0), buttons_h);
        let main = Rect::new(x0 + r(1.0), top + r(1.0), main_w, row_h);
        let ox = main.x + main_w + r(1.0);
        let ob_gap = layout_unit(r(0.5));
        let ob_each = (row_h - (outer_ids.len() as f32 - 1.0) * ob_gap) / outer_ids.len() as f32;
        let outer = outer_ids
            .iter()
            .enumerate()
            .map(|(i, (id, _, _))| {
                (
                    *id,
                    Rect::new(ox, main.y + i as f32 * (ob_each + ob_gap), outer_w, ob_each),
                )
            })
            .collect();
        // `width: 100%; padding-right: 0.5rem; margin-right: -0.5rem`: the
        // box reaches into the mount's padding.
        let list = Rect::new(x0 + r(1.0), top + buttons_h + r(1.0), r(27.5), list_h);
        let none = Rect::new(
            x0 + r(1.0) + r(2.0),
            top + buttons_h + r(1.0),
            r(23.0),
            mount_h - r(2.0),
        );
        let puzzle = Rect::new(x0 + r(29.0) + r(2.0), top, r(25.0), r(11.8));
        let play_w = canvas.measure(S, &t::play().to_uppercase(), r(1.3), false) + r(2.0);
        let play_h = r(0.8) + r(1.7);
        let puzzle_play = Rect::new(
            puzzle.x + puzzle.w - r(0.1) - r(1.0) - play_w,
            puzzle.y + r(0.1) + r(1.0),
            play_w,
            play_h,
        );
        Layout {
            logo,
            social,
            social_labels,
            language,
            settings,
            exit,
            container,
            buttons_area,
            main,
            outer,
            list,
            list_content,
            none,
            puzzle,
            puzzle_play,
            changelog,
            help_translate,
            port_note,
            tobspr,
        }
    }

    fn main_label(&self) -> String {
        if self.games().is_empty() {
            t::play()
        } else {
            t::r#continue()
        }
    }

    /// The big button's font size and line height: `SuperHeading` for
    /// play, `Heading` for continue.
    fn main_font(&self, ui: &Ui) -> (f32, f32) {
        if self.games().is_empty() {
            (ui.r(2.5), ui.r(2.4))
        } else {
            (ui.r(1.9), ui.r(2.1))
        }
    }

    /// The savegame row `i`'s box and its buttons: (row, rename, download,
    /// delete, resume).
    fn row_rects(
        &self,
        canvas: &Canvas,
        ui: &Ui,
        l: &Layout,
        i: usize,
    ) -> (Rect, Rect, Rect, Rect, Rect) {
        let r = |v: f32| ui.r(v);
        let row_h = r(1.0) + r(1.7) + r(0.1) + r(1.5);
        // A scrollbar (0.6rem, at the box's right edge) narrows the rows.
        let scrolls = l.list_content > l.list.h + 0.5;
        let row_w = r(27.0) - if scrolls { r(0.6) } else { 0.0 };
        let y = l.list.y + i as f32 * (row_h + r(0.5)) - self.scroll;
        let row = Rect::new(l.list.x, y, row_w, row_h);
        let inner = Rect::new(
            row.x + r(0.5),
            row.y + r(0.5),
            row.w - r(1.0),
            row.h - r(1.0),
        );
        // `grid-template-columns: 1fr 1fr auto auto` with 0.4rem gaps; the
        // resume button is 3.2rem plus a 0.4rem margin.
        let resume = Rect::new(inner.x + inner.w - r(3.2), inner.y, r(3.2), inner.h);
        let col3 = resume.x - r(0.4) - r(0.4) - r(1.5);
        let download = Rect::new(col3, inner.y, r(1.5), r(1.5));
        let delete = Rect::new(col3, inner.y + inner.h - r(1.5), r(1.5), r(1.5));
        let name = self.display_name(i);
        let name_w = canvas.measure(S, &name, r(1.3), false).min(r(14.0));
        let rename = Rect::new(
            inner.x + name_w + r(0.4),
            inner.y + (r(1.7) - r(1.0)) / 2.0,
            r(1.0),
            r(1.0),
        );
        (row, rename, download, delete, resume)
    }

    fn display_name(&self, i: usize) -> String {
        self.games()[i]
            .name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| t::unnamed().to_string())
    }

    fn target_at(&self, canvas: &Canvas, pos: [f32; 2]) -> Option<Target> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let [x, y] = pos;
        let hit = |r: &Rect| r.contains(x, y);
        let circle = |r: &Rect| {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            (x - cx).powi(2) + (y - cy).powi(2) <= (r.w / 2.0).powi(2)
        };
        if circle(&l.language) {
            return Some(Target::Language);
        }
        if circle(&l.settings) {
            return Some(Target::Settings);
        }
        if self.exit_button && circle(&l.exit) {
            return Some(Target::Exit);
        }
        for (i, s) in l.social.iter().enumerate() {
            // The link's box runs under the logo to the label.
            let mut b = *s;
            if l.social_labels {
                b.h += ui.r(0.3) + ui.r(1.3);
            }
            if hit(&b) {
                return Some(Target::Social(i));
            }
        }
        if hit(&l.main) {
            return Some(Target::Main);
        }
        for (id, rect) in &l.outer {
            if hit(rect) {
                return Some(*id);
            }
        }
        if hit(&l.list) {
            for i in 0..self.games().len() {
                let (row, rename, download, delete, resume) = self.row_rects(canvas, &ui, &l, i);
                if !hit(&row) {
                    continue;
                }
                for (rect, target) in [
                    (rename, Target::Rename(i)),
                    (download, Target::Download(i)),
                    (delete, Target::Delete(i)),
                    (resume, Target::Resume(i)),
                ] {
                    if hit(&rect) {
                        return Some(target);
                    }
                }
            }
        }
        if hit(&l.puzzle_play) {
            return Some(Target::Puzzle);
        }
        if hit(&l.changelog) {
            return Some(Target::Changelog);
        }
        if hit(&l.help_translate) {
            return Some(Target::HelpTranslate);
        }
        if hit(&l.port_note) {
            return Some(Target::PortNote);
        }
        if hit(&l.tobspr) {
            return Some(Target::Tobspr);
        }
        None
    }

    /// The pointer moved: hover transitions follow it.
    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        self.mouse = Some(pos);
        let target = if self.dialogs.is_open() {
            None
        } else {
            self.target_at(canvas, pos)
        };
        // `mouseout` cancels a press: releasing, even back over the button,
        // then does nothing.
        if matches!(self.pressed, Some(Some(p)) if target != Some(p)) {
            self.pressed = None;
        }
        self.set_hover(target, now);
    }

    pub fn mouse_left(&mut self, now: f64) {
        self.mouse = None;
        self.set_hover(None, now);
    }

    fn set_hover(&mut self, target: Option<Target>, now: f64) {
        if target == self.hovered {
            return;
        }
        for (t, on) in [(self.hovered, false), (target, true)] {
            if let Some(t) = t {
                let from = self.hover_amount(t, now);
                self.fades.insert(
                    t,
                    Fade {
                        from,
                        to: if on { 1.0 } else { 0.0 },
                        at: now,
                    },
                );
            }
        }
        self.hovered = target;
    }

    /// 0 (not hovered) to 1 (hovered), mid-transition in between.
    fn hover_amount(&self, t: Target, now: f64) -> f32 {
        self.fades.get(&t).map_or(0.0, |f| f.get(now))
    }

    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        if self.dialogs.is_open() {
            self.dialogs.mouse_down(canvas, pos, now);
            return;
        }
        let target = self.target_at(canvas, pos);
        self.pressed = Some(target);
        // Every button's click detector plays the click on touchdown; the
        // producer logo is a plain link.
        if target.is_some_and(|t| t != Target::Tobspr) {
            audio::play(Sound::UiClick);
        }
    }

    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<MenuAction> {
        if self.dialogs.is_open() {
            let answer = self.dialogs.mouse_up(canvas, pos, now)?;
            return self.on_answer(answer.purpose, answer.button, answer.option, now);
        }
        let pressed = self.pressed.take()??;
        if self.target_at(canvas, pos) != Some(pressed) {
            return None;
        }
        self.click(pressed, now)
    }

    pub fn wheel(&mut self, canvas: &Canvas, pos: [f32; 2], dy: f64) {
        if self.dialogs.is_open() {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        if l.list.contains(pos[0], pos[1]) {
            let max = (l.list_content - l.list.h).max(0.0);
            self.scroll = (self.scroll + dy as f32).clamp(0.0, max);
        }
    }

    /// A key went down (repeats included).
    pub fn key_down(&mut self, key: Key, now: f64) -> Option<MenuAction> {
        let repeat = !self.held.insert(key);
        if self.dialogs.is_open() {
            // A focused text box edits first (held keys repeat there).
            let ctrl = self.held.contains(&Key::Ctrl);
            let shift = self.held.contains(&Key::Shift);
            if self
                .dialogs
                .edit_key(key, ctrl, shift, &mut self.clipboard, now)
            {
                return None;
            }
            if repeat {
                return None;
            }
            let answer = self.dialogs.key_down(key)?;
            return self.on_answer(answer.purpose, answer.button, answer.option, now);
        }
        if repeat {
            return None;
        }
        // `onBackButton`: Escape leaves the app.
        (self.exit_button && key == Key::Escape).then_some(MenuAction::Exit)
    }

    pub fn key_up(&mut self, key: Key) {
        self.held.remove(&key);
    }

    /// Text typed on the keyboard, for the rename box.
    pub fn text_input(&mut self, text: &str, now: f64) {
        self.dialogs.text_input(text, now);
    }

    /// `requestImportSavegame`'s end: the picked file (`None` when the
    /// dialog was cancelled, an error when it couldn't be read) imported.
    pub fn import(&mut self, file: Option<Result<Vec<u8>, String>>, now: f64) {
        self.dialogs.close_loading();
        let result = match file {
            None => return,
            Some(Ok(bytes)) => self.store_mut().import(&bytes).map_err(|e| e.to_string()),
            Some(Err(e)) => Err(e),
        };
        match result {
            Ok(_) => self.dialogs.show_warning(
                Purpose::Info,
                &t::import_success_title(),
                &t::import_success_text(),
                &["ok:good"],
                now,
            ),
            Err(e) => self.dialogs.show_warning(
                Purpose::Info,
                &t::import_error_title(),
                &format!("{}:<br><br>{e}", t::import_error_text()),
                &["ok:good"],
                now,
            ),
        }
    }

    fn click(&mut self, target: Target, now: f64) -> Option<MenuAction> {
        match target {
            Target::Social(i) => Some(MenuAction::OpenUrl(SOCIAL[i].4)),
            Target::Settings => Some(MenuAction::Settings),
            Target::Exit => Some(MenuAction::Exit),
            Target::Main => {
                if self.games().is_empty() {
                    Some(MenuAction::NewGame)
                } else {
                    // `onContinueButtonClicked`: the latest `lastUpdate`.
                    let mut latest: Option<&SavegameMetadata> = None;
                    for g in self.games() {
                        if g.last_update > latest.map_or(0.0, |l| l.last_update) {
                            latest = Some(g);
                        }
                    }
                    latest.map(|g| MenuAction::Resume(g.internal_id.clone()))
                }
            }
            Target::NewGame => Some(MenuAction::NewGame),
            Target::Resume(i) => Some(MenuAction::Resume(self.games()[i].internal_id.clone())),
            Target::Delete(i) => {
                let game = &self.games()[i];
                let text = t::delete_text()
                    .replace("<savegameName>", &self.display_name(i))
                    .replace("<savegameLevel>", &game.level.to_string());
                self.pending_delete = Some(game.internal_id.clone());
                self.dialogs.show_warning(
                    Purpose::DeleteSavegame,
                    &t::delete_title(),
                    &text,
                    &["cancel:good", "delete:bad:timeout"],
                    now,
                );
                None
            }
            Target::Puzzle => {
                // `onPuzzleModeButtonClicked`: recommends level 12 first.
                if !self.games().iter().any(|g| g.level >= 12) {
                    self.dialogs.show_warning(
                        Purpose::PuzzleRecommendation,
                        &t::puzzle_title(),
                        &t::puzzle_text(),
                        &["cancel:good", "ok:bad:timeout"],
                        now,
                    );
                    return None;
                }
                Some(MenuAction::Puzzle)
            }
            Target::HelpTranslate => Some(MenuAction::OpenUrl(URL_TRANSLATE)),
            Target::PortNote => Some(MenuAction::OpenUrl(URL_PORT_SOURCE)),
            Target::Tobspr => Some(MenuAction::OpenUrl(URL_TOBSPR)),
            Target::Language => {
                // `onLanguageChooseClicked`.
                let ids: Vec<&str> = translations::LANGUAGES.iter().map(|l| l.0).collect();
                self.dialogs.show_option_chooser(
                    Purpose::SettingOption,
                    &shapez_render::strings::settings::label("language").0,
                    translations::LANGUAGES
                        .iter()
                        .map(|l| l.1.to_string())
                        .collect(),
                    ids.iter().position(|id| *id == self.language),
                    now,
                );
                None
            }
            Target::Mods => Some(MenuAction::Mods),
            Target::Import => {
                // `requestImportSavegame`: a loading dialog while the
                // picker is open.
                self.dialogs.show_loading("", now);
                Some(MenuAction::Import)
            }
            Target::Changelog => Some(MenuAction::Changelog),
            Target::Rename(i) => {
                // `requestRenameSavegame`.
                let game = &self.games()[i];
                let form = Form::new(
                    Vec::new(),
                    "",
                    None,
                    game.name.as_deref().unwrap_or(""),
                    Validator::SavegameName,
                    now,
                );
                self.pending_rename = Some(game.internal_id.clone());
                self.dialogs.show_form(
                    Purpose::RenameSavegame,
                    &t::rename_title(),
                    &t::rename_desc(),
                    form,
                    &["cancel:bad:escape", "ok:good:enter"],
                    true,
                    now,
                );
                None
            }
            Target::Download(i) => {
                // `downloadGame`: upstream's file (which shapez CE imports),
                // once the game reads.
                let game = &self.games()[i];
                let id = game.internal_id.clone();
                let filename = format!("{}.bin", game.name.as_deref().unwrap_or("unnamed"));
                let bytes = self.store.export(&id).ok()?;
                Some(MenuAction::Download { filename, bytes })
            }
        }
    }

    /// A dialog's button was pressed.
    fn on_answer(
        &mut self,
        purpose: Purpose,
        button: &str,
        option: Option<usize>,
        now: f64,
    ) -> Option<MenuAction> {
        if purpose == Purpose::SettingOption {
            // `updateLanguage` and the restart.
            let id = translations::LANGUAGES.get(option?)?.0;
            return (id != self.language).then(|| MenuAction::Language(id.to_string()));
        }
        if purpose == Purpose::PuzzleRecommendation {
            // `ok.add(() => this.onPuzzleModeButtonClicked(true))`.
            return (button == "ok").then_some(MenuAction::Puzzle);
        }
        if purpose == Purpose::RenameSavegame {
            let id = self.pending_rename.take()?;
            let text = self.dialogs.answered_text.take();
            if button == "ok"
                && let Some(text) = text
                && let Err(e) = self.store_mut().rename(&id, Some(text.trim().to_string()))
            {
                eprintln!("shapez: renaming the savegame failed: {e}");
            }
            return None;
        }
        if purpose == Purpose::DeleteSavegame {
            let id = self.pending_delete.take()?;
            if button == "delete" {
                if let Err(e) = self.store_mut().delete(&id) {
                    self.dialogs.show_warning(
                        Purpose::Info,
                        &t::delete_error_title(),
                        &format!("{}<br><br>{e}", t::delete_error_text()),
                        &["ok:good"],
                        now,
                    );
                }
                let ui_max = self.games().len();
                if ui_max == 0 {
                    self.scroll = 0.0;
                }
            }
        }
        None
    }

    /// `resumeGame`'s failure: the savegame couldn't be read.
    pub fn show_load_failure(&mut self, error: &str, now: f64) {
        self.dialogs.show_warning(
            Purpose::Info,
            &t::load_failure_title(),
            &format!("{}<br><br>{error}", t::load_failure_text()),
            &["ok:good"],
            now,
        );
    }

    pub fn draw(&self, canvas: &mut Canvas, now: f64, now_ms: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let (w, h) = (ui.w, ui.h);
        let full = Rect::new(0.0, 0.0, w, h);
        canvas.fill(
            S,
            full,
            if self.dark {
                DARK_BACKGROUND
            } else {
                BACKGROUND
            },
        );
        // The video: natural size, or scaled up to cover; centered.
        let [vw, vh] = BgVideo::NATURAL_SIZE;
        let scale = (w / vw).max(h / vh).max(1.0);
        let (dw, dh) = (vw * scale, vh * scale);
        let mut video = self.video.borrow_mut();
        if let Some(whole) = video.rest() {
            *video = whole;
            self.video_from.set(now);
        }
        let t_ms = (now - self.video_from.get()) * 1000.0 * VIDEO_RATE;
        let frame = video.frame_at(t_ms);
        let region = canvas.assets.bg_video_frame(&video, frame);
        // Fades in over 0.1s once it can play.
        let k = (((now - self.entered_at) / 0.1) as f32).clamp(0.0, 1.0);
        canvas.sprite(
            S,
            &region,
            Rect::new((w - dw) / 2.0, (h - dh) / 2.0, dw, dh),
            Rgba::WHITE.with_alpha(VIDEO_OPACITY * k),
        );
        // `&::after`: the strong vignette over the video.
        let dpr = canvas.dpr;
        let px = |v: f32| (v * dpr).round().max(1.0) as u32;
        // At its own size: the GPU stretches it smoothly over the screen (a
        // copy of the window's size took as much of the atlas as all the
        // sprites).
        if let Some(v) = canvas
            .assets
            .ui_image("vignette-strong.lossless.png", 192, 108)
        {
            canvas.sprite(S, &v, full, Rgba::WHITE);
        }
        // The video's frames are blurred already, but a quarter of the size
        // and as JPEGs, and the vignette is a 192x108 image stretched over
        // the screen: their texels show as a faint checker. A little more
        // blur over both makes the backdrop one smooth wash under the
        // frosted boxes (shapez.rs's own look).
        canvas.backdrop_blur(full, r(BACKDROP_BLUR_REM));
        let l = self.layout(canvas, &ui);
        let hover = |t: Target| self.hover_amount(t, now);
        let pressed = |t: Target| matches!(self.pressed, Some(Some(p)) if p == t);
        // `.pressed { transform: scale(0.98) }`: instant on every button
        // but the play and continue button, whose CSS eases `transform`
        // over 0.12 s.
        let press = |t: Target| {
            let timing = if t == Target::Main {
                crate::press::Timing::EASED
            } else {
                crate::press::Timing::STYLED
            };
            self.press_fx
                .get(&t, false, pressed(t), timing, now)
                .scale(0.98)
        };
        let scaled = |rect: Rect, t: Target| scale_rect(rect, press(t));

        // The logo.
        if let Some(logo) = canvas
            .assets
            .res_image("res/logo.png", px(l.logo.w), px(l.logo.h))
        {
            canvas.sprite(S, &logo, l.logo, Rgba::WHITE);
        }

        // The social links.
        for (i, (label, svg, size, pos_y, _)) in SOCIAL.iter().enumerate() {
            let t = Target::Social(i);
            let c = scaled(l.social[i], t);
            circle_shadow(canvas, &ui, c, FROST_SHADOW / 0.2);
            canvas.backdrop_blur_rounded(c, r(FROST_BLUR_REM), c.w / 2.0);
            circle(canvas, c, Rgba::WHITE.with_alpha(FROST_CARD_ALPHA));
            let lw = c.w * size;
            if let Some(logo) = canvas.assets.svg(svg, px(lw), px(lw)) {
                let lx = c.x + (c.w - lw) / 2.0;
                let ly = c.y + (c.h - lw) * pos_y;
                canvas.sprite(S, &logo, Rect::new(lx, ly, lw, lw), Rgba::WHITE);
            }
            if l.social_labels {
                let a = hover(t);
                if a > 0.0 {
                    text_line(
                        canvas,
                        &label.to_uppercase(),
                        c.x + c.w / 2.0,
                        l.social[i].y + l.social[i].h + r(0.3),
                        r(1.3),
                        r(1.0),
                        false,
                        LINK_TEXT.with_alpha(a),
                        Align::Center,
                    );
                }
            }
        }

        // The top-right buttons.
        {
            let t = Target::Language;
            let c = scale_rect(scaled(l.language, t), 0.98);
            let a = 0.8 + 0.2 * hover(t);
            circle_shadow(canvas, &ui, c, a);
            circle(canvas, c, Rgba::hex(0x222428).with_alpha(a));
            // `border-radius: 50%` clips the flag to the circle.
            let side = px(c.w);
            if let Some(flag) = canvas.assets.svg_rounded(
                &format!("res/ui/languages/{}.svg", self.language),
                side,
                px(c.h),
                side as f32 / 2.0,
            ) {
                canvas.sprite(S, &flag, c, Rgba::WHITE.with_alpha(a));
            }
        }
        for (t, rect, icon, size) in [
            (
                Target::Settings,
                l.settings,
                "icons/main_menu_settings.png",
                0.7,
            ),
            (Target::Exit, l.exit, "icons/main_menu_exit.png", 0.56),
        ]
        .into_iter()
        .filter(|(t, ..)| self.exit_button || *t != Target::Exit)
        {
            let c = scaled(rect, t);
            let a = 0.85 + 0.15 * hover(t);
            circle_shadow(canvas, &ui, c, a * FROST_SHADOW / 0.2);
            canvas.backdrop_blur_rounded(c, r(FROST_BLUR_REM), c.w / 2.0);
            circle(
                canvas,
                c,
                Rgba::WHITE.with_alpha(FROST_CARD_ALPHA + 0.3 * hover(t)),
            );
            let iw = c.w * size;
            if let Some(img) = canvas.assets.ui_image(icon, px(iw), px(iw)) {
                canvas.sprite(
                    S,
                    &img,
                    Rect::new(c.x + (c.w - iw) / 2.0, c.y + (c.h - iw) / 2.0, iw, iw),
                    Rgba::WHITE.with_alpha(a),
                );
            }
        }

        // The main box: frosted glass over the video (shapez.rs's own look:
        // upstream's box is near-opaque white), so the softer
        // `box-shadow: 0 0.9rem 1.5rem` is lighter than upstream's 0.2.
        let c = l.container;
        let (shadow, margin) = canvas
            .assets
            .box_shadow(c.w, c.h, r(0.6), 0.0, r(1.5), r(0.9));
        canvas.sprite(
            S,
            &shadow,
            Rect::new(
                c.x - margin,
                c.y + r(0.9) - margin,
                shadow.w as f32 / canvas.dpr,
                shadow.h as f32 / canvas.dpr,
            ),
            Rgba::from_rgba(0, 0, 0, FROST_SHADOW),
        );
        canvas.backdrop_blur_rounded(c, r(FROST_BLUR_REM), r(0.6));
        let container = if self.dark {
            DARK_CONTROLS.with_alpha(FROST_PANEL_ALPHA)
        } else {
            Rgba::WHITE.with_alpha(FROST_PANEL_ALPHA)
        };
        canvas.rounded_rect(S, c, r(0.6), container);
        canvas.rounded_rect_corners(
            S,
            l.buttons_area,
            r(0.6),
            [true, true, false, false],
            Rgba::from_rgba(0, 20, 40, 0.05),
        );
        // The big button.
        {
            let t = Target::Main;
            let rect = l.main;
            let start = canvas.list.len();
            let k = hover(t);
            let bg = mix(GREEN, GREEN_HOVER, k);
            canvas.rounded_rect(S, rect, r(0.48), bg);
            let (font, line) = self.main_font(&ui);
            let label = self.main_label().to_uppercase();
            let spacing = 0.1 * font;
            let tw = spaced_width(canvas, &label, font, spacing);
            spaced_text(
                canvas,
                &label,
                rect.x + (rect.w - tw) / 2.0 + spacing / 2.0,
                rect.y + (rect.h - line) / 2.0,
                line,
                font,
                spacing,
                Rgba::WHITE,
            );
            crate::press::scale_drawn(canvas, start, rect, press(t));
        }
        for (t, rect) in &l.outer {
            let color = if *t == Target::Mods { MODS } else { BLUE };
            let label = match t {
                Target::Import => t::import(),
                Target::NewGame => t::new_game(),
                _ => t::mods(),
            };
            let start = canvas.list.len();
            styled_button(
                canvas,
                &ui,
                *rect,
                &label.to_uppercase(),
                r(1.4),
                r(1.8),
                color,
                Rgba::WHITE,
                hover(*t),
            );
            crate::press::scale_drawn(canvas, start, *rect, press(*t));
        }

        // The savegame list.
        let text = if self.dark { Rgba::WHITE } else { BODY_TEXT };
        let games = self.games();
        if games.is_empty() {
            let lines = wrap(canvas, &t::no_savegames(), r(1.3), false, l.none.w);
            let total = lines.len() as f32 * r(1.7);
            let mut y = l.none.y + (l.none.h - total) / 2.0;
            for line in lines {
                text_line(
                    canvas,
                    &line,
                    l.none.x + l.none.w / 2.0,
                    y,
                    r(1.7),
                    r(1.3),
                    false,
                    text.with_alpha(0.5),
                    Align::Center,
                );
                y += r(1.7);
            }
        } else {
            let old_clip = canvas.list.clip;
            canvas.list.clip = Some(l.list);
            for (i, game) in games.iter().enumerate() {
                let (row, rename, download, delete, resume) = self.row_rects(canvas, &ui, &l, i);
                if row.y + row.h < l.list.y || row.y > l.list.y + l.list.h {
                    continue;
                }
                let row_bg = if self.dark {
                    DARK_ROW.with_alpha(FROST_CARD_ALPHA)
                } else {
                    Rgba::WHITE.with_alpha(FROST_CARD_ALPHA)
                };
                canvas.rounded_rect(S, row, r(0.6), row_bg);
                let inner_x = row.x + r(0.5);
                // Blink keeps each offset in 1/64 px (`LayoutUnit`), which
                // decides the pixel row the text lands on.
                let top = layout_unit(row.y) + layout_unit(r(0.5));
                // The name, cut at 14rem.
                let name = self.display_name(i);
                let name_clip = Rect::new(inner_x, top, r(14.0), r(1.7));
                canvas.list.clip = Some(intersect(l.list, name_clip));
                text_line(
                    canvas,
                    &name,
                    inner_x,
                    top,
                    r(1.7),
                    r(1.3),
                    false,
                    text,
                    Align::Left,
                );
                canvas.list.clip = Some(l.list);
                let col_w = (download.x - r(0.4) - inner_x - r(0.4)) / 2.0;
                let level = if game.level > 0 {
                    t::level().replace("<x>", &game.level.to_string())
                } else {
                    t::level_unknown().to_string()
                };
                let line2 = top + layout_unit(r(1.7)) + layout_unit(r(0.1));
                text_line(
                    canvas,
                    &level,
                    inner_x,
                    line2,
                    r(1.3),
                    r(1.0),
                    false,
                    text.with_alpha(0.5),
                    Align::Left,
                );
                let ago = time_ago((now_ms - game.last_update) / 1000.0);
                text_line(
                    canvas,
                    &ago,
                    inner_x + col_w + r(0.4),
                    line2,
                    r(1.3),
                    r(1.0),
                    false,
                    text.with_alpha(0.5),
                    Align::Left,
                );
                // The small icon buttons: 0.4 opacity, 0.5 on hover.
                for (t, rect, icon, size) in [
                    (Target::Rename(i), rename, "icons/edit_key.png", 0.9),
                    (Target::Download(i), download, "icons/download.png", 0.8),
                    (Target::Delete(i), delete, "icons/delete.png", 0.8),
                ] {
                    let rect = scaled(rect, t);
                    let a = 0.4 + 0.1 * hover(t);
                    let iw = rect.w * size;
                    if let Some(img) = canvas.assets.ui_image(icon, px(iw), px(iw)) {
                        let start = canvas.list.len();
                        canvas.sprite(
                            S,
                            &img,
                            Rect::new(
                                rect.x + (rect.w - iw) / 2.0,
                                rect.y + (rect.h - iw) / 2.0,
                                iw,
                                iw,
                            ),
                            Rgba::WHITE.with_alpha(a),
                        );
                        if self.dark {
                            canvas.list.invert_from(start);
                        }
                    }
                }
                let t = Target::Resume(i);
                let rect = scaled(resume, t);
                let a = 1.0 - 0.1 * hover(t);
                let resume = if self.dark { DARK_RESUME } else { DARK };
                canvas.rounded_rect(S, rect, r(0.48), resume.with_alpha(a));
                let iw = rect.w * 0.4;
                if let Some(img) = canvas.assets.ui_image("icons/play.png", px(iw), px(iw)) {
                    canvas.sprite(
                        S,
                        &img,
                        Rect::new(
                            rect.x + (rect.w - iw) / 2.0,
                            rect.y + (rect.h - iw) / 2.0,
                            iw,
                            iw,
                        ),
                        Rgba::WHITE.with_alpha(a),
                    );
                }
            }
            canvas.list.clip = old_clip;
            // The scrollbar: 0.6rem at the list's right edge.
            if l.list_content > l.list.h + 0.5 {
                let track = Rect::new(l.list.x + l.list.w - r(0.6), l.list.y, r(0.6), l.list.h);
                canvas.fill(S, track, Rgba::from_rgba(0, 0, 0, 0.05));
                let th = (l.list.h * l.list.h / l.list_content).max(r(1.0));
                let max = l.list_content - l.list.h;
                let ty = track.y + (track.h - th) * (self.scroll / max);
                canvas.rounded_rect(
                    S,
                    Rect::new(track.x, ty, track.w, th),
                    r(0.3),
                    Rgba::hex(0xcdd0d4),
                );
            }
        }

        // The puzzle DLC box.
        {
            let p = l.puzzle;
            let (shadow, margin) = canvas
                .assets
                .box_shadow(p.w, p.h, r(0.6), 0.0, r(1.0), r(0.5));
            canvas.sprite(
                S,
                &shadow,
                Rect::new(
                    p.x - margin,
                    p.y + r(0.5) - margin,
                    shadow.w as f32 / canvas.dpr,
                    shadow.h as f32 / canvas.dpr,
                ),
                // Upstream 0.4; halved like the frosted boxes' shadows.
                Rgba::from_rgba(0, 0, 0, 2.0 * FROST_SHADOW),
            );
            let (pw, ph) = (px(p.w), px(p.h));
            let dpr = canvas.dpr;
            let key = format!("main_menu/puzzle@{pw}x{ph}");
            let mut region = canvas.assets.atlas.get(&key);
            // (Read and decoded once: this runs every frame.)
            if region.is_none()
                && let Some(source) = shapez_render::resources::Resources::default_source()
                    .read("res/ui/puzzle_460x215_15.png")
            {
                region = Some(canvas.assets.cached(&key, || {
                    Image::decode_png_bytes(&source, "puzzle").map_or(Image::new(1, 1), |src| {
                        puzzle_box(
                            &src,
                            pw,
                            ph,
                            ui.r(0.1) * dpr,
                            ui.r(0.5) * dpr,
                            ui.r(0.6) * dpr,
                        )
                    })
                }));
            }
            if let Some(region) = region {
                canvas.sprite(S, &region, p, Rgba::WHITE);
            }
            let t = Target::Puzzle;
            let b = l.puzzle_play;
            let start = canvas.list.len();
            let (shadow, margin) = canvas
                .assets
                .box_shadow(b.w, b.h, r(0.48), 0.0, r(0.9), r(0.2));
            canvas.sprite(
                S,
                &shadow,
                Rect::new(
                    b.x - margin,
                    b.y + r(0.2) - margin,
                    shadow.w as f32 / canvas.dpr,
                    shadow.h as f32 / canvas.dpr,
                ),
                Rgba::from_rgba(0, 0, 0, 0.4),
            );
            styled_button(
                canvas,
                &ui,
                b,
                &t::play().to_uppercase(),
                r(1.3),
                r(1.7),
                PUZZLE_GREEN,
                PUZZLE_TEXT,
                hover(t),
            );
            crate::press::scale_drawn(canvas, start, b, press(t));
        }

        // The footer.
        for (t, rect, label) in [
            (Target::Changelog, l.changelog, t::changelog()),
            (Target::HelpTranslate, l.help_translate, t::help_translate()),
            (Target::PortNote, l.port_note, PORT_NOTE.to_string()),
        ] {
            let a = 0.6 + 0.4 * hover(t);
            let start = canvas.list.len();
            text_line(
                canvas,
                &label,
                rect.x + r(0.2),
                rect.y + r(0.2),
                r(1.3),
                r(1.0),
                false,
                Rgba::from_rgba(0, 0, 0, a),
                Align::Left,
            );
            crate::press::scale_drawn(canvas, start, rect, press(t));
        }
        {
            let t = Target::Tobspr;
            let rect = scaled(l.tobspr, t);
            let a = 0.75 + 0.1 * hover(t);
            let (iw, ih) = (px(rect.w), px(rect.h));
            let key = format!("main_menu/tobspr@{iw}x{ih}");
            if let Some(bytes) = shapez_render::resources::Resources::default_source()
                .read("res/logo-tobspr-games.svg")
            {
                let region = canvas.assets.cached(&key, || {
                    // `filter: invert(100%)`, premultiplied: a - c.
                    let mut img = Image::render_svg(&bytes, "tobspr", iw, ih)
                        .unwrap_or_else(|_| Image::new(1, 1));
                    for p in img.data.as_chunks_mut::<4>().0 {
                        for c in 0..3 {
                            p[c] = p[3].saturating_sub(p[c]);
                        }
                    }
                    img
                });
                canvas.sprite(S, &region, rect, Rgba::WHITE.with_alpha(a));
            }
        }

        self.dialogs.draw(canvas, self.mouse, now);
    }

    /// The box of a clickable part, for tests and tools: `"main"`,
    /// `"new_game"`, `"settings"`, `"exit"`, `"resume:N"`, `"delete:N"`,
    /// `"puzzle"`.
    pub fn rect_of(&self, canvas: &Canvas, name: &str) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let (what, index) = match name.split_once(':') {
            Some((a, b)) => (a, b.parse::<usize>().ok()?),
            None => (name, 0),
        };
        let outer = |t: Target| l.outer.iter().find(|(id, _)| *id == t).map(|(_, r)| *r);
        Some(match what {
            "main" => l.main,
            "import" => outer(Target::Import)?,
            "new_game" => outer(Target::NewGame)?,
            "mods" => outer(Target::Mods)?,
            "settings" => l.settings,
            "exit" => l.exit,
            "language" => l.language,
            "puzzle" => l.puzzle_play,
            "changelog" => l.changelog,
            "port_note" => l.port_note,
            "resume" | "delete" | "rename" | "download" => {
                if index >= self.games().len() {
                    return None;
                }
                let (_, rename, download, delete, resume) = self.row_rects(canvas, &ui, &l, index);
                match what {
                    "resume" => resume,
                    "delete" => delete,
                    "rename" => rename,
                    _ => download,
                }
            }
            _ => return None,
        })
    }
}

/// A `.styledButton`: rounded, 0.9 opacity on hover, centered label.
#[allow(clippy::too_many_arguments)]
fn styled_button(
    canvas: &mut Canvas,
    ui: &Ui,
    rect: Rect,
    label: &str,
    size: f32,
    line: f32,
    bg: Rgba,
    fg: Rgba,
    hover: f32,
) {
    let a = 1.0 - 0.1 * hover;
    canvas.rounded_rect(S, rect, ui.r(0.48), bg.with_alpha(a));
    text_line(
        canvas,
        label,
        rect.x + rect.w / 2.0,
        rect.y + (rect.h - line) / 2.0,
        line,
        size,
        false,
        fg.with_alpha(a),
        Align::Center,
    );
}

fn circle(canvas: &mut Canvas, rect: Rect, color: Rgba) {
    canvas.rounded_rect(S, rect, rect.w / 2.0, color);
}

/// `box-shadow: 0 0.2rem 0.3rem rgba(0, 0, 0, 0.1)` on a circle.
fn circle_shadow(canvas: &mut Canvas, ui: &Ui, rect: Rect, opacity: f32) {
    let (shadow, margin) =
        canvas
            .assets
            .box_shadow(rect.w, rect.h, rect.w / 2.0, 0.0, ui.r(0.3), ui.r(0.2));
    canvas.sprite(
        S,
        &shadow,
        Rect::new(
            rect.x - margin,
            rect.y + ui.r(0.2) - margin,
            shadow.w as f32 / canvas.dpr,
            shadow.h as f32 / canvas.dpr,
        ),
        Rgba::from_rgba(0, 0, 0, 0.1 * opacity),
    );
}

fn scale_rect(r: Rect, k: f32) -> Rect {
    let (w, h) = (r.w * k, r.h * k);
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let mut out = a;
    for i in 0..4 {
        out.0[i] = a.0[i] + (b.0[i] - a.0[i]) * k;
    }
    out
}

/// The width of `text` with `letter-spacing` (after every letter).
/// Right-to-left text is laid out whole, without the spacing: Arabic
/// letters join (CSS has no spacing in cursive scripts) and both read
/// from the right.
fn spaced_width(canvas: &Canvas, text: &str, size: f32, spacing: f32) -> f32 {
    if shapez_render::text::has_rtl(text) {
        return canvas.measure(S, text, size, false);
    }
    text.chars()
        .map(|c| canvas.measure(S, &c.to_string(), size, false) + spacing)
        .sum()
}

/// `text` with `letter-spacing`, in a line box of `line_h` at `top`.
#[allow(clippy::too_many_arguments)]
fn spaced_text(
    canvas: &mut Canvas,
    text: &str,
    x: f32,
    top: f32,
    line_h: f32,
    size: f32,
    spacing: f32,
    color: Rgba,
) {
    if shapez_render::text::has_rtl(text) {
        let x = x - spacing / 2.0;
        text_line(
            canvas,
            text,
            x,
            top,
            line_h,
            size,
            false,
            color,
            Align::Left,
        );
        return;
    }
    let mut pen = x - spacing / 2.0;
    for c in text.chars() {
        let s = c.to_string();
        text_line(
            canvas,
            &s,
            pen,
            top,
            line_h,
            size,
            false,
            color,
            Align::Left,
        );
        pen += canvas.measure(S, &s, size, false) + spacing;
    }
}

/// The puzzle DLC box's picture: `background: url() center -0.5rem /
/// cover repeat` inside a 0.1rem `rgba(0, 0, 0, 0.1)` border, corners
/// rounded (`overflow: hidden`), `w` x `h` device pixels.
fn puzzle_box(src: &Image, w: u32, h: u32, border: f32, shift: f32, radius: f32) -> Image {
    // The background is laid out in the padding box (inside the border)
    // and painted under the border too.
    let (pw, ph) = (w as f32 - 2.0 * border, h as f32 - 2.0 * border);
    let scale = (pw / src.width as f32).max(ph / src.height as f32);
    let (sw, sh) = (
        (src.width as f32 * scale).round().max(1.0) as u32,
        (src.height as f32 * scale).round().max(1.0) as u32,
    );
    let scaled = src.resized(sw, sh);
    let ox = border + (pw - sw as f32) / 2.0;
    let oy = border - shift;
    let mut out = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            // `repeat`: tiles in both directions.
            let sx = ((x as f32 - ox).floor() as i64).rem_euclid(sw as i64) as u32;
            let sy = ((y as f32 - oy).floor() as i64).rem_euclid(sh as i64) as u32;
            let mut p = scaled.pixel(sx, sy);
            // Inside the rounded box, and the border's tint.
            let d =
                rounded_box_distance(x as f32 + 0.5, y as f32 + 0.5, w as f32, h as f32, radius);
            let coverage = (0.5 - d).clamp(0.0, 1.0);
            if d > -border {
                let tint = (border + d.min(0.0)).clamp(0.0, 1.0).min(1.0);
                let k = 0.1
                    * if d > -border + 1.0 {
                        1.0
                    } else {
                        tint.max(0.0)
                    };
                for c in &mut p[..3] {
                    *c = (*c as f32 * (1.0 - k)).round() as u8;
                }
            }
            for c in &mut p {
                *c = (*c as f32 * coverage).round() as u8;
            }
            let i = ((y * w + x) * 4) as usize;
            out.data[i..i + 4].copy_from_slice(&p);
        }
    }
    out
}

/// Signed distance from `(x, y)` to the edge of a `w` x `h` box with
/// corners rounded by `r` (negative inside).
fn rounded_box_distance(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (x - w / 2.0).abs() - (w / 2.0 - r);
    let qy = (y - h / 2.0).abs() - (h / 2.0 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_ago_matches_upstream() {
        assert_eq!(time_ago(0.5), "0 seconds ago");
        assert_eq!(time_ago(1.0), "one second ago");
        assert_eq!(time_ago(59.9), "59 seconds ago");
        assert_eq!(time_ago(60.0), "one minute ago");
        assert_eq!(time_ago(600.0), "10 minutes ago");
        assert_eq!(time_ago(3600.0), "one hour ago");
        assert_eq!(time_ago(86400.0 * 3.0), "3 days ago");
    }
}
