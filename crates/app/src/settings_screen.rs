//! `SettingsState` (`states/settings.js`, `settings.scss`,
//! `profile/setting_types.js`): the settings screen. A sidebar with the
//! four categories, keybindings, mods and about over the version line, and a scrolling list of setting cards: an enum opens
//! an option chooser, a bool is a switch, a range is a slider. Every change
//! is saved to `app_settings.bin` at once.

use std::collections::HashMap;
use std::path::PathBuf;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::strings::settings as T;
use shapez_render::text::Align;
use shapez_render::translations;
use shapez_save::{AppSettings, SettingValue};

use crate::audio::{self, Sound};
use crate::dialogs::{Dialogs, Purpose};
use crate::hud::{S, Ui, text_line, wrap};
use crate::input::Key;
use crate::main_menu::time_ago;
use crate::textual::Page;

/// The categories (`enumCategories`) and their settings, in the order of
/// `settingHandles`.
pub const CATEGORIES: [(&str, &[&str]); 4] = [
    (
        "general",
        &[
            "language",
            "soundVolume",
            "musicVolume",
            "fullscreen",
            "enableColorBlindHelper",
        ],
    ),
    (
        "userInterface",
        &[
            "uiScale",
            "offerHints",
            "theme",
            "vignette",
            "compactBuildingInfo",
        ],
    ),
    (
        "performance",
        &[
            "refreshRate",
            "lowQualityMapResources",
            "disableTileGrid",
            "lowQualityTextures",
            "simplifiedBelts",
        ],
    ),
    (
        "advanced",
        &[
            "autosaveInterval",
            "scrollWheelSensitivity",
            "movementSpeed",
            "enableMousePan",
            "shapeTooltipAlwaysOn",
            "alwaysMultiplace",
            "zoomToCursor",
            "clearCursorOnDeleteWhilePlacing",
            "enableTunnelSmartplace",
            "disableCutDeleteWarnings",
            "rotationByBuilding",
            "displayChunkBorders",
            "pickMinerOnPatch",
            "mapResourcesScale",
        ],
    ),
];

// ---- colors (settings.scss, common.scss, variables.scss) -----------------

const PAGE_BG: Rgba = Rgba::hex(0xdee1ea);
const TITLE_COLOR: Rgba = Rgba::from_rgba(51, 52, 56, 1.0);
const BODY_TEXT: Rgba = Rgba::hex(0x555555);
const CARD_BG: Rgba = Rgba::hex(0xeeeff5);
const BUTTON_TEXT: Rgba = Rgba::hex(0x777a7f);
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
const DESC_TEXT: Rgba = Rgba::hex(0xaaadb2);
const VERSION_TEXT: Rgba = Rgba::hex(0xaaadaf);
const ENUM_HOVER: Rgba = Rgba::hex(0xfafafa);
/// `$mainBgColor` 3% darker, the switch and the slider's track.
const CONTROL_BG: Rgba = Rgba::from_rgba(213, 217, 228, 1.0);
const CONTROL_BG_HOVER: Rgba = Rgba::from_rgba(197, 203, 218, 1.0);
/// `$themeColor`, and 15% lighter on hover.
const THEME: Rgba = Rgba::hex(0x393747);
const THEME_HOVER: Rgba = Rgba::from_rgba(92, 88, 114, 1.0);
const SCROLL_TRACK: Rgba = Rgba::from_rgba(0, 0, 0, 0.05);
const SCROLL_THUMB: Rgba = Rgba::hex(0xcdd0d4);
const SCROLL_THUMB_HOVER: Rgba = Rgba::hex(0xd8dce0);

/// The dark theme's colors (`DarkThemeOverride` in `settings.scss`,
/// `textual_game_state.scss` and `common.scss`).
#[derive(Clone, Copy)]
struct Palette {
    page: Rgba,
    title: Rgba,
    container: Rgba,
    text: Rgba,
    card: Rgba,
    button: Rgba,
    button_text: Rgba,
    enum_bg: Rgba,
    enum_hover: Rgba,
    enum_text: Rgba,
    enum_icon: &'static str,
    switch_off: Rgba,
    switch_off_hover: Rgba,
    switch_on: Rgba,
    switch_on_hover: Rgba,
    track: Rgba,
    thumb: Rgba,
    thumb_hover: Rgba,
}

const LIGHT: Palette = Palette {
    page: PAGE_BG,
    title: TITLE_COLOR,
    container: Rgba::WHITE,
    text: BODY_TEXT,
    card: CARD_BG,
    button: CARD_BG,
    button_text: BUTTON_TEXT,
    enum_bg: Rgba::WHITE,
    enum_hover: ENUM_HOVER,
    enum_text: BODY_TEXT,
    enum_icon: "icons/enum_selector.png",
    switch_off: CONTROL_BG,
    switch_off_hover: CONTROL_BG_HOVER,
    switch_on: THEME,
    switch_on_hover: THEME_HOVER,
    track: CONTROL_BG,
    thumb: THEME,
    thumb_hover: THEME_HOVER,
};

/// `$darkModeControlsBackground` (the game background 5% darker).
const DARK_CONTROLS: Rgba = Rgba::from_rgba(72, 76, 88, 1.0);

const DARK: Palette = Palette {
    page: Rgba::hex(0x535866),
    title: Rgba::hex(0xe2e0db),
    container: DARK_CONTROLS,
    text: Rgba::hex(0xeeeeee),
    // The game background 10% darker; the controls 5% darker.
    card: Rgba::from_rgba(60, 64, 74, 1.0),
    button: Rgba::from_rgba(61, 64, 74, 1.0),
    button_text: Rgba::hex(0xcccccc),
    enum_bg: DARK_CONTROLS,
    enum_hover: Rgba::from_rgba(67, 71, 82, 1.0),
    enum_text: Rgba::hex(0xdddddd),
    enum_icon: "icons/enum_selector_white.png",
    // `.value.checkbox`: the hover only applies outside the dark theme.
    switch_off: Rgba::hex(0x74767b),
    switch_off_hover: Rgba::hex(0x74767b),
    switch_on: BLUE,
    switch_on_hover: BLUE,
    track: DARK_CONTROLS,
    // The thumb's `#eee` shadow outranks `:hover`.
    thumb: Rgba::hex(0xeeeeee),
    thumb_hover: Rgba::hex(0xeeeeee),
};

/// What the screen asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsAction {
    /// The back button or Escape: back to where the screen was opened from.
    Back,
    /// A setting changed (and was saved): the app applies it.
    Changed(&'static str),
    /// `moveToStateAddGoBack` to a textual state: keybindings, mods, about.
    Open(crate::textual::Page),
    /// The restart dialog's restart button (`performRestart`).
    Restart,
}

/// Something on the screen that takes the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Back,
    Category(usize),
    Keybindings,
    Mods,
    About,
    /// The value of the active category's setting at this index.
    Value(usize),
    ScrollThumb,
}

/// A CSS transition between two numbers.
#[derive(Debug, Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    at: f64,
    seconds: f64,
}

impl Tween {
    fn still(v: f32) -> Tween {
        Tween {
            from: v,
            to: v,
            at: f64::NEG_INFINITY,
            seconds: 1.0,
        }
    }

    fn get(&self, now: f64) -> f32 {
        let k = (((now - self.at) / self.seconds) as f32).clamp(0.0, 1.0);
        // ease-in-out
        let e = k * k * (3.0 - 2.0 * k);
        self.from + (self.to - self.from) * e
    }

    fn retarget(&mut self, to: f32, now: f64) {
        if self.to != to {
            *self = Tween {
                from: self.get(now),
                to,
                at: now,
                seconds: self.seconds,
            };
        }
    }
}

/// One setting card's boxes.
#[derive(Debug, Clone, Copy)]
struct Card {
    rect: Rect,
    row: Rect,
    label_top: f32,
    /// The `.value` element (`data-setting`): the click target.
    value: Rect,
    /// A range's `<input>`.
    input: Rect,
    desc_top: f32,
}

/// Where everything is for one window size.
#[derive(Debug, Clone)]
struct Layout {
    back: Rect,
    title_x: f32,
    title_top: f32,
    container: Rect,
    /// Categories, keybindings, mods.
    sidebar_buttons: Vec<(Target, Rect)>,
    /// Below `$layoutBreak` (1000px): the sidebar is a three-column grid of
    /// centred buttons above the list.
    narrow: bool,
    about: Rect,
    version_top: f32,
    /// The scrolling `.categoryContainer` (its padding box).
    list: Rect,
    /// The cards' width.
    card_w: f32,
    scrollbar: Rect,
}

pub struct SettingsScreen {
    pub settings: AppSettings,
    /// Where `app_settings.bin` is kept.
    dir: PathBuf,
    pub dialogs: Dialogs,
    category: usize,
    scroll: f32,
    hovered: Option<Target>,
    pressed: Option<Option<Target>>,
    /// The hover transitions (`opacity` of the sidebar buttons, the enum
    /// background).
    hovers: HashMap<Target, Tween>,
    /// Each switch's knob (0 off, 1 on) and its background's "checked"
    /// and "hover" amounts.
    switches: HashMap<&'static str, (Tween, Tween, Tween)>,
    /// A slider being dragged: the setting and its value so far.
    dragging: Option<(&'static str, f64)>,
    /// The scrollbar thumb being dragged: the pointer's y and the scroll
    /// when it was pressed.
    scroll_drag: Option<(f32, f32)>,
    /// The enum setting an open option chooser is for, and its values.
    choosing: Option<(&'static str, Vec<String>)>,
    pub mouse: Option<[f32; 2]>,
    /// The version line: `<version> @ <badge> @ <commit>`, and the build
    /// time (Unix ms), if known.
    version: String,
    built_ms: Option<f64>,
    /// Floating over the running game (opened from its pause menu): the
    /// page shows the game through it.
    pub overlay: bool,
}

impl SettingsScreen {
    pub fn new(settings: AppSettings, dir: PathBuf) -> SettingsScreen {
        let commit = option_env!("SHAPEZ_COMMIT").unwrap_or("unknown");
        let mut screen = SettingsScreen {
            settings,
            dir,
            dialogs: Dialogs::default(),
            category: 0,
            scroll: 0.0,
            hovered: None,
            pressed: None,
            hovers: HashMap::new(),
            switches: HashMap::new(),
            dragging: None,
            scroll_drag: None,
            choosing: None,
            mouse: None,
            version: format!(
                "{} @ {} @ {}",
                env!("CARGO_PKG_VERSION"),
                T::version_prod(),
                commit
            ),
            built_ms: option_env!("SHAPEZ_BUILD_TIME").and_then(|s| s.parse().ok()),
            overlay: false,
        };
        screen.dialogs.dark = screen.is_dark();
        screen
    }

    /// The theme setting picks the palette at once (`applyGameTheme`).
    fn is_dark(&self) -> bool {
        self.settings.enum_id("theme") == "dark"
    }

    fn ids(&self) -> &'static [&'static str] {
        CATEGORIES[self.category].1
    }

    // ---- layout ------------------------------------------------------------

    /// A sidebar button's width with its label on one line: `1.4rem`
    /// uppercase text and `1rem` padding each side.
    fn button_w(canvas: &Canvas, ui: &Ui, label: &str) -> f32 {
        canvas.measure(S, &label.to_uppercase(), ui.r(1.4), false) + ui.r(2.0)
    }

    /// The header's `h1`: the back button and the title.
    fn header(canvas: &Canvas, l: &Layout) -> Rect {
        let size = (l.back.h / 3.0) * 2.5;
        let title_w = canvas.measure(S, &T::title().to_uppercase(), size, false);
        Rect::new(l.back.x, l.back.y, l.title_x + title_w - l.back.x, l.back.h)
    }

    fn layout(&self, canvas: &Canvas, ui: &Ui) -> Layout {
        let r = |v: f32| ui.r(v);
        // `body`: `padding: 3.2rem`; the header bar is `3rem` high.
        let pad = r(3.2);
        let back = Rect::new(pad - r(0.5), pad, r(3.0), r(3.0));
        let title_x = pad + r(3.5);
        let title_top = pad + (r(3.0) - r(2.4)) / 2.0;
        let top = pad + r(3.0) + r(2.0);
        let container = Rect::new(pad, top, ui.w - 2.0 * pad, ui.h - top - pad);
        let inner = Rect::new(
            container.x + r(1.0),
            container.y + r(1.0),
            container.w - r(2.0),
            container.h - r(2.0),
        );
        let narrow = ui.w < 1000.0;
        let (sidebar_buttons, about, version_top, list) = if narrow {
            // `grid-template-columns: 1fr 1fr 1fr; grid-gap: 0.5rem`, the
            // buttons `3rem` high keeping their `0.3rem` bottom margin;
            // `.other` spans two columns as its own two-column grid, the
            // version bar (still shown: its `display: grid` comes later)
            // in its second row after a `1rem` margin. The list takes the
            // `1fr` row `1rem` below.
            let gap = r(0.5);
            let col_w = (inner.w - 2.0 * gap) / 3.0;
            let button_h = r(3.0);
            let pitch = button_h + r(0.3) + gap;
            let cell = |i: usize| {
                Rect::new(
                    inner.x + (i % 3) as f32 * (col_w + gap),
                    inner.y + (i / 3) as f32 * pitch,
                    col_w,
                    button_h,
                )
            };
            let buttons: Vec<(Target, Rect)> = (0..CATEGORIES.len())
                .map(Target::Category)
                .chain([Target::Keybindings, Target::Mods])
                .enumerate()
                .map(|(i, t)| (t, cell(i)))
                .collect();
            let rows = buttons.len().div_ceil(3);
            let other_y = inner.y + rows as f32 * pitch;
            let about = Rect::new(inner.x, other_y, col_w, button_h);
            let version_top = other_y + button_h + gap + r(1.0);
            let list_y = version_top + 2.0 * r(1.3) + r(1.0);
            let list = Rect::new(inner.x, list_y, inner.w, inner.y + inner.h - list_y);
            (buttons, about, version_top, list)
        } else {
            // The sidebar's `auto` column: its max-content width, which is
            // the `.other` block's about and privacy buttons on one line
            // (inline blocks, a space apart), held to 21rem..32rem. The
            // privacy button is gone here but keeps its room, so the
            // sidebar and the cards line up with upstream's.
            let space = canvas.measure(S, "a a", ui.r(1.4), false)
                - canvas.measure(S, "aa", ui.r(1.4), false);
            let content_w = Self::button_w(canvas, ui, &T::about())
                + space
                + Self::button_w(canvas, ui, "Privacy Policy");
            let sidebar_w = content_w.clamp(r(21.0), r(32.0));
            let button_h = r(2.4);
            let pitch = button_h + r(0.3);
            let mut sidebar_buttons = Vec::new();
            let mut y = inner.y;
            for i in 0..CATEGORIES.len() {
                sidebar_buttons.push((
                    Target::Category(i),
                    Rect::new(inner.x, y, sidebar_w, button_h),
                ));
                y += pitch;
            }
            for t in [Target::Keybindings, Target::Mods] {
                sidebar_buttons.push((t, Rect::new(inner.x, y, sidebar_w, button_h)));
                y += pitch;
            }
            // `.other`: at the bottom; the about button, `1rem`, the
            // two-line version bar.
            let version_h = 2.0 * r(1.3);
            let other_h = pitch + r(1.0) + version_h;
            let other_y = inner.y + inner.h - other_h;
            let about = Rect::new(inner.x, other_y, sidebar_w, button_h);
            let version_top = other_y + pitch + r(1.0);
            let list_x = inner.x + sidebar_w + r(1.0);
            let list = Rect::new(list_x, inner.y, inner.x + inner.w - list_x, inner.h);
            (sidebar_buttons, about, version_top, list)
        };
        // `::-webkit-scrollbar { width: 0.6rem }`, in whole pixels.
        let bar_w = r(0.6).round();
        let scrollbar = Rect::new(list.x + list.w - bar_w, list.y, bar_w, list.h);
        let card_w = list.w - r(1.0) - bar_w;
        Layout {
            back,
            title_x,
            title_top,
            container,
            sidebar_buttons,
            narrow,
            about,
            version_top,
            list,
            card_w,
            scrollbar,
        }
    }

    /// The width of an enum's value box: its text, at least `10rem`, with
    /// `0.4rem` padding and `1.5rem` on the right for the arrow.
    fn enum_w(canvas: &Canvas, ui: &Ui, text: &str) -> f32 {
        let text_w = canvas.measure(S, text, ui.r(1.3), false);
        text_w.max(ui.r(10.0)) + ui.r(0.4) + ui.r(1.5)
    }

    fn range_label(value: f64) -> String {
        T::range_slider_percentage()
            .replace("<amount>", &((value * 100.0).round() as i64).to_string())
    }

    /// The cards of the active category, unscrolled (y from the list's top).
    fn cards(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> (Vec<Card>, f32) {
        let r = |v: f32| ui.r(v);
        let mut out = Vec::new();
        let mut y = l.list.y;
        let row_w = l.card_w - r(2.0);
        for &id in self.ids() {
            let x = l.list.x;
            let row_x = x + r(1.0);
            let right = row_x + row_w;
            let (vw, vh) = match self.settings_value(id) {
                SettingValue::Enum(v) => (Self::enum_w(canvas, ui, &enum_text(id, &v)), r(2.5)),
                SettingValue::Bool(_) => (r(3.5) + r(0.6), r(1.7) + r(0.6)),
                SettingValue::Range(v) => {
                    let v = self
                        .dragging
                        .filter(|(d, _)| *d == id)
                        .map_or(v, |(_, v)| v);
                    let lw = canvas.measure(S, &Self::range_label(v), r(1.3), false);
                    (lw + r(0.5) + r(10.0), r(1.7))
                }
            };
            let row_h = r(2.1).max(vh);
            let row = Rect::new(row_x, y + r(1.0), row_w, row_h);
            let value = Rect::new(right - vw, row.y + (row_h - vh) / 2.0, vw, vh);
            let input = Rect::new(
                right - r(10.0),
                value.y + (vh - r(1.6)) / 2.0,
                r(10.0),
                r(1.6),
            );
            let desc_lines = wrap(canvas, &T::label(id).1, r(1.0), false, row_w)
                .len()
                .max(1);
            let desc_top = row.y + row_h + r(0.5);
            let h = r(2.0) + row_h + r(0.5) + desc_lines as f32 * r(1.3);
            out.push(Card {
                rect: Rect::new(x, y, l.card_w, h),
                row,
                label_top: row.y + (row_h - r(2.1)) / 2.0,
                value,
                input,
                desc_top,
            });
            y += h + r(0.5);
        }
        (out, y - l.list.y)
    }

    fn settings_value(&self, id: &str) -> SettingValue {
        self.settings
            .get(id)
            .cloned()
            .unwrap_or(SettingValue::Bool(false))
    }

    fn max_scroll(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> f32 {
        let (_, content) = self.cards(canvas, ui, l);
        (content - l.list.h).max(0.0)
    }

    /// The scrollbar thumb, if the list overflows.
    fn thumb(&self, l: &Layout, content: f32) -> Option<Rect> {
        if content <= l.list.h {
            return None;
        }
        let h = (l.list.h * l.list.h / content).max(l.scrollbar.w);
        let max = content - l.list.h;
        let y = l.list.y + self.scroll / max * (l.list.h - h);
        Some(Rect::new(l.scrollbar.x, y, l.scrollbar.w, h))
    }

    fn target_at(&self, canvas: &Canvas, pos: [f32; 2]) -> Option<Target> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let inside = |r: &Rect| r.contains(pos[0], pos[1]);
        // The whole `h1` (button and title) goes back.
        if inside(&l.back) || inside(&Self::header(canvas, &l)) {
            return Some(Target::Back);
        }
        for (t, r) in &l.sidebar_buttons {
            if inside(r) {
                return Some(*t);
            }
        }
        if inside(&l.about) {
            return Some(Target::About);
        }
        if inside(&l.list) {
            let (cards, content) = self.cards(canvas, &ui, &l);
            if let Some(t) = self.thumb(&l, content)
                && inside(&t)
            {
                return Some(Target::ScrollThumb);
            }
            for (i, c) in cards.iter().enumerate() {
                let mut v = c.value;
                v.y -= self.scroll;
                if inside(&v) {
                    return Some(Target::Value(i));
                }
            }
        }
        None
    }

    // ---- input -------------------------------------------------------------

    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        self.mouse = Some(pos);
        if let Some((id, _)) = self.dragging {
            let v = self.slider_value(canvas, id, pos);
            self.dragging = Some((id, v));
            return;
        }
        if let Some((y0, s0)) = self.scroll_drag {
            let ui = Ui::new(canvas.camera.viewport);
            let l = self.layout(canvas, &ui);
            let (_, content) = self.cards(canvas, &ui, &l);
            if let Some(t) = self.thumb(&l, content) {
                let max = content - l.list.h;
                let per_px = max / (l.list.h - t.h);
                self.scroll = (s0 + (pos[1] - y0) * per_px).clamp(0.0, max);
            }
            return;
        }
        let target = if self.dialogs.is_open() {
            None
        } else {
            self.target_at(canvas, pos)
        };
        // CE's click detectors cancel a press when the pointer leaves the
        // element: no click, even if it comes back before the release.
        if let Some(Some(p)) = self.pressed
            && target != Some(p)
        {
            self.pressed = None;
        }
        self.set_hover(target, now);
    }

    pub fn mouse_left(&mut self, now: f64) {
        self.mouse = None;
        if matches!(self.pressed, Some(Some(t)) if t != Target::ScrollThumb) {
            self.pressed = None;
        }
        self.set_hover(None, now);
    }

    fn set_hover(&mut self, target: Option<Target>, now: f64) {
        if target == self.hovered {
            return;
        }
        for (t, on) in [(self.hovered, 0.0), (target, 1.0)] {
            if let Some(t) = t {
                self.hovers
                    .entry(t)
                    .or_insert(Tween {
                        seconds: 0.12,
                        ..Tween::still(0.0)
                    })
                    .retarget(on, now);
                if let Target::Value(i) = t
                    && let Some(id) = self.ids().get(i)
                    && is_bool(id)
                {
                    let checked = self.settings.bool(id);
                    let sw = self.switch(id, checked);
                    sw.2.retarget(on, now);
                }
            }
        }
        self.hovered = target;
    }

    fn hover_amount(&self, t: Target, now: f64) -> f32 {
        self.hovers.get(&t).map_or(0.0, |f| f.get(now))
    }

    fn switch(&mut self, id: &'static str, checked: bool) -> &mut (Tween, Tween, Tween) {
        let v = if checked { 1.0 } else { 0.0 };
        self.switches.entry(id).or_insert((
            Tween {
                seconds: 0.4,
                ..Tween::still(v)
            },
            Tween {
                seconds: 0.3,
                ..Tween::still(v)
            },
            Tween {
                seconds: 0.3,
                ..Tween::still(0.0)
            },
        ))
    }

    /// A slider's value under the pointer: the thumb's center follows it,
    /// 8 px in from each end.
    fn slider_value(&self, canvas: &Canvas, id: &str, pos: [f32; 2]) -> f64 {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let (cards, _) = self.cards(canvas, &ui, &l);
        let Some(i) = self.ids().iter().position(|x| *x == id) else {
            return 0.0;
        };
        let input = cards[i].input;
        let thumb = 16.0;
        (((pos[0] - input.x - thumb / 2.0) / (input.w - thumb)) as f64).clamp(0.0, 1.0)
    }

    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        if self.dialogs.is_open() {
            self.dialogs.mouse_down(canvas, pos, now);
            return;
        }
        let target = self.target_at(canvas, pos);
        if target == Some(Target::ScrollThumb) {
            self.scroll_drag = Some((pos[1], self.scroll));
            return;
        }
        // The header, the buttons, the categories and every setting have
        // click detectors that play the click on touchdown.
        if target.is_some() {
            audio::play(Sound::UiClick);
        }
        // A press on a slider's input moves its thumb there and drags it.
        if let Some(Target::Value(i)) = target {
            let id = self.ids()[i];
            if is_range(id) {
                let ui = Ui::new(canvas.camera.viewport);
                let l = self.layout(canvas, &ui);
                let (cards, _) = self.cards(canvas, &ui, &l);
                let mut input = cards[i].input;
                input.y -= self.scroll;
                if input.contains(pos[0], pos[1]) {
                    let v = self.slider_value(canvas, id, pos);
                    self.dragging = Some((id, v));
                }
            }
        }
        self.pressed = Some(target);
    }

    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<SettingsAction> {
        if self.dialogs.is_open() {
            let answer = self.dialogs.mouse_up(canvas, pos, now)?;
            return self.on_answer(answer.purpose, answer.button, answer.option, now);
        }
        if self.scroll_drag.take().is_some() {
            self.mouse_move(canvas, pos, now);
            return None;
        }
        // The slider's `change`: the value, rounded to two decimals.
        let released = self.dragging.take();
        let pressed = self.pressed.take();
        if let Some((id, v)) = released {
            let v = (v * 100.0).round() / 100.0;
            self.pressed = None;
            return self.set(id, SettingValue::Range(v), now);
        }
        let pressed = pressed??;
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
            let max = self.max_scroll(canvas, &ui, &l);
            self.scroll = (self.scroll + dy as f32).clamp(0.0, max);
        }
    }

    pub fn key_down(&mut self, key: Key, now: f64) -> Option<SettingsAction> {
        if self.dialogs.is_open() {
            let answer = self.dialogs.key_down(key)?;
            return self.on_answer(answer.purpose, answer.button, answer.option, now);
        }
        // `onBackButton`.
        (key == Key::Escape).then_some(SettingsAction::Back)
    }

    fn click(&mut self, target: Target, now: f64) -> Option<SettingsAction> {
        match target {
            Target::Back => Some(SettingsAction::Back),
            Target::Category(i) => {
                // `setActiveCategory`: the categories share one scrolling
                // container, which keeps its position (clamped to the new
                // content when drawn).
                self.category = i;
                self.hovered = None;
                None
            }
            Target::Keybindings => Some(SettingsAction::Open(Page::Keybindings)),
            Target::Mods => Some(SettingsAction::Open(Page::Mods)),
            Target::About => Some(SettingsAction::Open(Page::About)),
            Target::Value(i) => {
                let id = self.ids()[i];
                match self.settings_value(id) {
                    // `BoolSetting.modify`: flip it.
                    SettingValue::Bool(b) => self.set(id, SettingValue::Bool(!b), now),
                    // `EnumSetting.modify`: the option chooser.
                    SettingValue::Enum(current) => {
                        let values = enum_values(id);
                        let texts = values.iter().map(|v| enum_text(id, v)).collect();
                        let active = values.iter().position(|v| *v == current);
                        self.dialogs.show_option_chooser(
                            Purpose::SettingOption,
                            &T::label(id).0,
                            texts,
                            active,
                            now,
                        );
                        self.choosing = Some((id, values));
                        None
                    }
                    // `RangeSetting.modify` on a click: the slider's value,
                    // which is already set.
                    SettingValue::Range(_) => None,
                }
            }
            Target::ScrollThumb => None,
        }
    }

    fn on_answer(
        &mut self,
        purpose: Purpose,
        button: &str,
        option: Option<usize>,
        now: f64,
    ) -> Option<SettingsAction> {
        match purpose {
            Purpose::SettingOption => {
                let (id, values) = self.choosing.take()?;
                let value = values.get(option?)?.clone();
                if self.settings.enum_id(id) == value {
                    return None;
                }
                let action = self.set(id, SettingValue::Enum(value), now);
                // `restartRequired` (only the language's).
                if id == "language" {
                    self.dialogs.show_custom(
                        Purpose::RestartRequired,
                        &T::restart_required_title(),
                        &T::restart_required_text(),
                        &["later:grey", "restart:misc"],
                        now,
                    );
                }
                action
            }
            Purpose::RestartRequired => (button == "restart").then_some(SettingsAction::Restart),
            _ => None,
        }
    }

    /// `updateSetting` and `save`; the switch animates to its new state.
    fn set(&mut self, id: &'static str, value: SettingValue, now: f64) -> Option<SettingsAction> {
        if let SettingValue::Bool(b) = value {
            let target = if b { 1.0 } else { 0.0 };
            let sw = self.switch(id, !b);
            sw.0.retarget(target, now);
            sw.1.retarget(target, now);
        }
        if !self.settings.set(id, value) {
            return None;
        }
        self.dialogs.dark = self.is_dark();
        if let Err(e) = self.settings.save(&self.dir) {
            eprintln!("shapez: saving the settings failed: {e}");
        }
        Some(SettingsAction::Changed(id))
    }

    // ---- drawing -----------------------------------------------------------

    pub fn draw(&self, canvas: &mut Canvas, now: f64, now_ms: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let l = self.layout(canvas, &ui);
        let dpr = canvas.dpr;
        let px = |v: f32| (v * dpr).round().max(1.0) as u32;
        let dark = self.is_dark();
        let p = if dark { &DARK } else { &LIGHT };
        // Over the game: frosted glass (the shell blurs the game first).
        let frosted;
        let p = if self.overlay {
            use crate::hud::{FROST_CARD_ALPHA, FROST_PAGE_ALPHA, FROST_PANEL_ALPHA};
            frosted = Palette {
                page: p.page.with_alpha(FROST_PAGE_ALPHA),
                container: p.container.with_alpha(FROST_PANEL_ALPHA),
                card: p.card.with_alpha(FROST_CARD_ALPHA),
                button: p.button.with_alpha(FROST_CARD_ALPHA),
                ..*p
            };
            &frosted
        } else {
            p
        };
        canvas.fill(S, Rect::new(0.0, 0.0, ui.w, ui.h), p.page);
        let mouse = self.mouse.filter(|_| !self.dialogs.is_open());
        let pressed = |t: Target, _rect: Rect| {
            !self.dialogs.is_open() && matches!(self.pressed, Some(Some(p)) if p == t)
        };

        // The header: the back button (`70%` of its box) and the title.
        // Its click detector is on the whole `h1`, which presses to 98%.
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
            &T::title().to_uppercase(),
            l.title_x,
            l.title_top,
            r(2.4),
            r(2.5),
            false,
            p.title,
            Align::Left,
        );
        if pressed(Target::Back, l.back) {
            let h1 = Self::header(canvas, &l);
            crate::press::scale_drawn(canvas, header_start, h1, 0.98);
        }

        // `.container .content`.
        canvas.rounded_rect(S, l.container, r(0.6), p.container);

        // The sidebar.
        let mut buttons: Vec<(Target, Rect, String)> = l
            .sidebar_buttons
            .iter()
            .map(|(t, rect)| {
                let label = match t {
                    Target::Category(i) => T::category(CATEGORIES[*i].0),
                    Target::Keybindings => T::keybindings(),
                    _ => T::mods(),
                };
                (*t, *rect, label)
            })
            .collect();
        buttons.push((Target::About, l.about, T::about()));
        for (t, rect, label) in buttons {
            let active = t == Target::Category(self.category);
            let (bg, fg) = if active {
                (BLUE, Rgba::WHITE)
            } else {
                (p.button, p.button_text)
            };
            let a = if active {
                1.0
            } else {
                1.0 - 0.1 * self.hover_amount(t, now)
            };
            canvas.rounded_rect(S, rect, r(0.48), bg.with_alpha(a));
            // Narrow: `text-align: center` in a 3rem button whose 2rem
            // content box centres the line.
            let (x, top, align) = if l.narrow {
                (rect.x + rect.w / 2.0, rect.y + r(0.6), Align::Center)
            } else {
                (rect.x + r(1.0), rect.y + r(0.3), Align::Left)
            };
            text_line(
                canvas,
                &label.to_uppercase(),
                x,
                top,
                r(1.8),
                r(1.4),
                false,
                fg.with_alpha(a),
                align,
            );
        }
        let built = self.built_ms.map_or_else(
            || "unknown".to_string(),
            |ms| time_ago(((now_ms - ms) / 1000.0).max(0.0)),
        );
        let lines = [
            self.version.clone(),
            T::build_date().replace("<at-date>", &built),
        ];
        for (i, line) in lines.iter().enumerate() {
            text_line(
                canvas,
                line,
                l.about.x,
                l.version_top + i as f32 * r(1.3),
                r(1.3),
                r(1.0),
                false,
                VERSION_TEXT,
                Align::Left,
            );
        }

        // The cards, scrolled and cut to the container.
        let (cards, content) = self.cards(canvas, &ui, &l);
        let old_clip = canvas.list.clip;
        canvas.list.clip = Some(Rect::new(l.list.x, l.list.y, l.list.w, l.list.h));
        for (i, (&id, card)) in self.ids().iter().zip(&cards).enumerate() {
            let dy = -self.scroll;
            let shift = |rect: Rect| Rect::new(rect.x, rect.y + dy, rect.w, rect.h);
            let rect = shift(card.rect);
            if rect.y > l.list.y + l.list.h || rect.y + rect.h < l.list.y {
                continue;
            }
            canvas.rounded_rect(S, rect, r(0.6), p.card);
            let (title, desc) = T::label(id);
            text_line(
                canvas,
                &title.to_uppercase(),
                card.row.x,
                card.label_top + dy,
                r(2.1),
                r(1.6),
                false,
                p.text,
                Align::Left,
            );
            for (k, line) in wrap(canvas, &desc, r(1.0), false, card.row.w)
                .iter()
                .enumerate()
            {
                text_line(
                    canvas,
                    line,
                    card.row.x,
                    card.desc_top + dy + k as f32 * r(1.3),
                    r(1.3),
                    r(1.0),
                    false,
                    DESC_TEXT,
                    Align::Left,
                );
            }
            let t = Target::Value(i);
            let value = shift(card.value);
            let scaled = if pressed(t, value) && !is_range(id) {
                scale_rect(value, 0.98)
            } else {
                value
            };
            match self.settings_value(id) {
                SettingValue::Enum(v) => {
                    let bg = mix(p.enum_bg, p.enum_hover, self.hover_amount(t, now));
                    let k = scaled.w / value.w;
                    canvas.rounded_rect(S, scaled, r(0.6) * k, bg);
                    let content_w = value.w - r(0.4) - r(1.5);
                    let text_cx = scaled.x + (r(0.4) + content_w / 2.0) * k;
                    text_line(
                        canvas,
                        &enum_text(id, &v),
                        text_cx,
                        scaled.y + r(0.4) * k,
                        r(1.7) * k,
                        r(1.3) * k,
                        false,
                        p.enum_text,
                        Align::Center,
                    );
                    let s = r(1.5) * k;
                    let ax = scaled.x + scaled.w - (r(0.5) + r(1.5)) * k;
                    let ay = scaled.y + (scaled.h - s) / 2.0 + r(0.1) * k;
                    if let Some(img) = canvas.assets.ui_image(p.enum_icon, px(s), px(s)) {
                        canvas.sprite(S, &img, Rect::new(ax, ay, s, s), Rgba::WHITE);
                    }
                }
                SettingValue::Bool(checked) => {
                    let (knob_t, checked_t, hover_t) =
                        self.switches.get(id).copied().unwrap_or_else(|| {
                            let v = if checked { 1.0 } else { 0.0 };
                            (Tween::still(v), Tween::still(v), Tween::still(0.0))
                        });
                    let c = checked_t.get(now);
                    let h = hover_t.get(now);
                    let off = mix(p.switch_off, p.switch_off_hover, h);
                    let on = mix(p.switch_on, p.switch_on_hover, h);
                    let k = scaled.w / value.w;
                    canvas.rounded_rect(S, scaled, scaled.h / 2.0, mix(off, on, c));
                    let knob = Rect::new(
                        scaled.x + (r(0.3) + r(1.5) * knob_t.get(now)) * k,
                        scaled.y + r(0.3) * k,
                        r(2.0) * k,
                        r(1.7) * k,
                    );
                    canvas.rounded_rect(S, knob, knob.h / 2.0, Rgba::WHITE);
                }
                SettingValue::Range(v) => {
                    let v = self
                        .dragging
                        .filter(|(d, _)| *d == id)
                        .map_or(v, |(_, v)| v);
                    text_line(
                        canvas,
                        &Self::range_label(v),
                        value.x,
                        value.y,
                        r(1.7),
                        r(1.3),
                        false,
                        p.text,
                        Align::Left,
                    );
                    let input = shift(card.input);
                    let track = Rect::new(input.x, input.y + (input.h - 16.0) / 2.0, input.w, 16.0);
                    canvas.rounded_rect(S, track, 8.0, p.track);
                    let hover = mouse.is_some_and(|m| input.contains(m[0], m[1]))
                        || self.dragging.is_some_and(|(d, _)| d == id);
                    let thumb =
                        Rect::new(input.x + v as f32 * (input.w - 16.0), track.y, 16.0, 16.0);
                    canvas.rounded_rect(S, thumb, 8.0, if hover { p.thumb_hover } else { p.thumb });
                }
            }
        }
        canvas.list.clip = old_clip;

        // `overflow-y: scroll`: the track always shows, the thumb when the
        // list overflows.
        canvas.fill(S, l.scrollbar, SCROLL_TRACK);
        if let Some(t) = self.thumb(&l, content) {
            let hover = self.scroll_drag.is_some() || mouse.is_some_and(|m| t.contains(m[0], m[1]));
            canvas.rounded_rect(
                S,
                t,
                (t.w / 2.0).min(r(0.6)),
                if hover {
                    SCROLL_THUMB_HOVER
                } else {
                    SCROLL_THUMB
                },
            );
        }

        self.dialogs.draw(canvas, self.mouse, now);
    }

    /// The box of a part of the screen, for tests and tools: `back`,
    /// `category:<i>`, `keybindings`, `mods`, `about`,
    /// `value:<i>` (the active category's setting) or `input:<i>` (a
    /// slider).
    pub fn rect_of(&self, canvas: &Canvas, name: &str) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, &ui);
        let (what, index) = match name.split_once(':') {
            Some((a, b)) => (a, b.parse::<usize>().ok()?),
            None => (name, 0),
        };
        let side = |t: Target| {
            l.sidebar_buttons
                .iter()
                .find(|(x, _)| *x == t)
                .map(|(_, r)| *r)
        };
        let scrolled = |mut r: Rect| {
            r.y -= self.scroll;
            r
        };
        Some(match what {
            "back" => l.back,
            "category" => side(Target::Category(index))?,
            "keybindings" => side(Target::Keybindings)?,
            "mods" => side(Target::Mods)?,
            "about" => l.about,
            "value" => scrolled(self.cards(canvas, &ui, &l).0.get(index)?.value),
            "input" => scrolled(self.cards(canvas, &ui, &l).0.get(index)?.input),
            "card" => scrolled(self.cards(canvas, &ui, &l).0.get(index)?.rect),
            _ => return None,
        })
    }

    /// Selects a category (for tools).
    pub fn set_category(&mut self, index: usize) {
        if index < CATEGORIES.len() {
            self.category = index;
        }
    }
}

fn is_bool(id: &str) -> bool {
    matches!(AppSettings::default().get(id), Some(SettingValue::Bool(_)))
}

fn is_range(id: &str) -> bool {
    matches!(AppSettings::default().get(id), Some(SettingValue::Range(_)))
}

/// The values an enum setting offers.
fn enum_values(id: &str) -> Vec<String> {
    shapez_save::settings::enum_options(id)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// An enum value's text (`textGetter`).
fn enum_text(id: &str, value: &str) -> String {
    match id {
        "language" => translations::language_name(value)
            .unwrap_or(value)
            .to_string(),
        "refreshRate" => T::tickrate_hz().replace("<amount>", value),
        _ => T::option(id, value).unwrap_or_else(|| value.to_string()),
    }
}

fn scale_rect(r: Rect, k: f32) -> Rect {
    let (w, h) = (r.w * k, r.h * k);
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let mut out = a;
    for i in 0..4 {
        out.0[i] = a.0[i] + (b.0[i] - a.0[i]) * k;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_switches_the_palette_at_once() {
        let dir = std::env::temp_dir().join(format!("shapez-rs-theme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut screen = SettingsScreen::new(AppSettings::default(), dir.clone());
        assert!(!screen.is_dark() && !screen.dialogs.dark);
        screen.set("theme", SettingValue::Enum("dark".into()), 0.0);
        assert!(screen.is_dark() && screen.dialogs.dark);
        // Saved at once, so the next screen starts dark too.
        let again = SettingsScreen::new(AppSettings::load(&dir), dir.clone());
        assert!(again.dialogs.dark);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn below_1000px_the_sidebar_becomes_a_grid_above_the_list() {
        use shapez_render::assets::Assets;
        use shapez_render::camera::Camera;
        use shapez_render::draw::DrawList;
        let screen = SettingsScreen::new(AppSettings::default(), std::env::temp_dir());
        let mut assets = Assets::load_default().unwrap();
        let mut list = DrawList::default();
        let viewport = [900.0, 700.0];
        let canvas = Canvas::new(&mut list, &mut assets, Camera::new(viewport), 1.0);
        let l = screen.layout(&canvas, &Ui::new(viewport));
        // Upstream's boxes at 900 x 700 (`getBoundingClientRect`). Chrome
        // lays out in 64ths of a pixel, so a little drift adds up.
        let near = |r: Rect, x: f32, y: f32, w: f32, h: f32| {
            let ok = [(r.x, x), (r.y, y), (r.w, w), (r.h, h)]
                .iter()
                .all(|(a, b)| (a - b).abs() < 0.15);
            assert!(ok, "{r:?} vs {x} {y} {w} {h}");
        };
        assert!(l.narrow);
        near(l.sidebar_buttons[0].1, 55.84, 122.33, 258.34, 39.89);
        near(l.sidebar_buttons[2].1, 585.81, 122.33, 258.34, 39.89);
        near(l.sidebar_buttons[5].1, 585.81, 172.84, 258.34, 39.89);
        near(l.about, 55.84, 223.36, 258.34, 39.89);
        assert!((l.version_top - 283.19).abs() < 0.15, "{}", l.version_top);
        near(l.list, 55.84, 331.08, 788.31, 313.08);
        // At 1000px and up it's the side column again.
        let viewport = [1000.0, 700.0];
        let canvas = Canvas::new(&mut list, &mut assets, Camera::new(viewport), 1.0);
        let l = screen.layout(&canvas, &Ui::new(viewport));
        assert!(!l.narrow && l.list.x > l.about.x + l.about.w);
    }
}
