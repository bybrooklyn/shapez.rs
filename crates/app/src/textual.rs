//! The textual states (`core/textual_game_state.tsx`,
//! `textual_game_state.scss`): a header with the back button and a title
//! over one scrolling white box. Three of them hang off the settings:
//! `KeybindingsState` (`states/keybindings.js`, `keybindings.scss`): every
//! keybinding, each one changeable and resettable; `ModsState`
//! (`states/mods.tsx`): the installed mods, which here are none; and
//! `AboutState` (`states/about.js`, `about.scss`): the logo and the credits.
//! The main menu's footer opens `ChangelogState` (`states/changelog.js`,
//! `changelog.scss`): every version's changes.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_save::AppSettings;

use crate::audio::{self, Sound};
use crate::changelog_data::CHANGELOG;
use crate::dialogs::{Dialogs, Purpose};
use crate::hud::{S, Ui, layout_unit, text_line, wrap};
use crate::input::{Key, MouseButton, keymap, label_of_code};
use crate::main_menu::{URL_DISCORD, URL_GITHUB};

/// Which textual state this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Keybindings,
    Mods,
    About,
    Changelog,
}

/// What the screen asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextualAction {
    /// `onBackButton`.
    Back,
    /// `openExternalLink`.
    OpenUrl(String),
    /// The keybinding overrides changed (and were saved).
    KeybindingsChanged,
}

/// Something on the screen that takes the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Back,
    /// `.resetBindings`.
    ResetAll,
    /// A keybinding's edit button, by its index in [`keymap::KEYMAPPINGS`].
    Edit(usize),
    /// A keybinding's reset button.
    ResetOne(usize),
    /// A link in the about text or the changelog.
    Link(usize),
    ScrollThumb,
}

/// `$mainBgColor`.
const PAGE_BG: Rgba = Rgba::hex(0xdee1ea);
const TITLE: Rgba = Rgba::from_rgba(51, 52, 56, 1.0);
/// The body's `color`.
const BODY_TEXT: Rgba = Rgba::hex(0x555555);
/// `$colorBlueBright`.
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
/// The changelog's `.date`.
const DATE: Rgba = Rgba::hex(0xaaabaf);
/// The changelog's `strong`.
const STRONG: Rgba = Rgba::hex(0xaaaaaa);
/// `$darkModeControlsBackground`.
const DARK_CONTROLS: Rgba = Rgba::from_rgba(72, 76, 88, 1.0);
const SCROLL_TRACK: Rgba = Rgba::from_rgba(0, 0, 0, 0.05);
const SCROLL_THUMB: Rgba = Rgba::hex(0xcdd0d4);
const SCROLL_THUMB_HOVER: Rgba = Rgba::hex(0xd8dce0);

#[derive(Clone, Copy)]
struct Palette {
    page: Rgba,
    title: Rgba,
    content: Rgba,
    text: Rgba,
    hint_bg: Rgba,
    entry_text: Rgba,
    entry_border: Rgba,
}

const LIGHT: Palette = Palette {
    page: PAGE_BG,
    title: TITLE,
    content: Rgba::WHITE,
    text: BODY_TEXT,
    hint_bg: Rgba::hex(0xeeeeee),
    entry_text: Rgba::hex(0x888c8f),
    entry_border: Rgba::hex(0xeeeeee),
};

const DARK: Palette = Palette {
    page: Rgba::hex(0x535866),
    title: Rgba::hex(0xe2e0db),
    content: DARK_CONTROLS,
    text: Rgba::hex(0xeeeeee),
    // `$darkModeControlsBackground` 4% darker.
    hint_bg: Rgba::from_rgba(63, 66, 77, 1.0),
    entry_text: Rgba::hex(0xc0c4c8),
    entry_border: Rgba::hex(0x888888),
};

/// One line of a keybinding category.
#[derive(Debug, Clone, Copy)]
enum Row {
    /// A `.categoryLabel` (the category's index in [`keymap::CATEGORIES`]).
    Label(usize, f32),
    /// An `.entry`, by its index in [`keymap::KEYMAPPINGS`]: its top.
    Entry(usize, f32),
}

/// A run of rich text (the about text, a changelog line): its letters,
/// a link (index) or not, `<strong>` or not, and the margins and padding
/// around it, in rem.
#[derive(Debug, Clone)]
struct Run {
    text: String,
    link: Option<usize>,
    strong: bool,
    margin_left: f32,
    margin_right: f32,
}

/// A paragraph of rich text: its words (`None` is a `<br>`).
type Words = Vec<Option<Vec<Run>>>;

/// One changelog entry's markup, parsed.
struct ChangelogEntry {
    version: &'static str,
    date: &'static str,
    items: Vec<Words>,
}

/// One changelog entry laid out: its top (from the content's inner top),
/// its header line's height and baseline, and its items' lines with each
/// item's top.
struct EntryLayout {
    top: f32,
    header_h: f32,
    baseline: f32,
    items: Vec<(f32, Vec<Vec<Placed>>)>,
}

/// The changelog laid out for one width (and rem).
struct ChangelogLayout {
    key: (f32, f32),
    entries: Vec<EntryLayout>,
    height: f32,
}

/// A laid-out run: where it starts on its line.
#[derive(Debug, Clone)]
struct Placed {
    run: Run,
    x: f32,
    w: f32,
}

/// Where everything is for one window size.
struct Layout {
    back: Rect,
    title_x: f32,
    title_top: f32,
    /// `.container > .content` (its border box).
    content: Rect,
    /// The scrolled area inside the padding (the content box).
    inner: Rect,
    scrollbar: Rect,
}

pub struct TextualScreen {
    pub page: Page,
    pub settings: AppSettings,
    /// Where `app_settings.bin` is kept.
    dir: PathBuf,
    pub dialogs: Dialogs,
    /// Floating over the running game: the page shows the game through
    /// it.
    pub overlay: bool,
    scroll: f32,
    hovered: Option<Target>,
    pressed: Option<Option<Target>>,
    /// The reset-all button's eased hover.
    fx: crate::press::Fx<Target>,
    /// The scrollbar thumb being dragged: the pointer's y and the scroll
    /// when it was pressed.
    scroll_drag: Option<(f32, f32)>,
    /// The keybinding the open "change keybinding" dialog is for.
    editing: Option<usize>,
    pub mouse: Option<[f32; 2]>,
    /// The about text's or the changelog's links.
    links: Vec<String>,
    changelog: Vec<ChangelogEntry>,
    changelog_layout: RefCell<Option<Rc<ChangelogLayout>>>,
}

impl TextualScreen {
    pub fn new(page: Page, settings: AppSettings, dir: PathBuf) -> TextualScreen {
        let mut screen = TextualScreen {
            page,
            settings,
            dir,
            dialogs: Dialogs::default(),
            overlay: false,
            scroll: 0.0,
            hovered: None,
            pressed: None,
            fx: Default::default(),
            scroll_drag: None,
            editing: None,
            mouse: None,
            links: Vec::new(),
            changelog: Vec::new(),
            changelog_layout: RefCell::new(None),
        };
        screen.dialogs.dark = screen.is_dark();
        if page == Page::Changelog {
            let mut links = Vec::new();
            screen.changelog = CHANGELOG
                .iter()
                .map(|e| ChangelogEntry {
                    version: e.version,
                    date: e.date,
                    items: e
                        .entries
                        .iter()
                        .map(|text| rich_runs(text, 0.0, &mut links))
                        .collect(),
                })
                .collect();
            screen.links = links;
        } else {
            rich_runs(&about_body(), ABOUT_LINK_MARGIN, &mut screen.links);
        }
        screen
    }

    fn is_dark(&self) -> bool {
        self.settings.enum_id("theme") == "dark"
    }

    fn title(&self) -> String {
        match self.page {
            Page::Keybindings => t("keybindings.title"),
            Page::Mods => t("mods.title"),
            Page::About => t("about.title"),
            Page::Changelog => t("changelog.title"),
        }
    }

    // ---- layout ------------------------------------------------------------

    fn layout(&self, ui: &Ui, overflow: bool) -> Layout {
        let r = |v: f32| ui.r(v);
        // `.gameState.textualState`: `padding: 3.2rem`; the header bar is
        // `3rem` high with `2rem` under it.
        let pad = r(3.2);
        let back = Rect::new(pad - r(0.5), pad, r(3.0), r(3.0));
        let title_x = pad + r(3.5);
        let title_top = pad + (r(3.0) - r(2.4)) / 2.0;
        let top = pad + r(3.0) + r(2.0);
        let mut content = Rect::new(pad, top, ui.w - 2.0 * pad, ui.h - top - pad);
        // `.content`: `padding: 1rem` (none on the about page, whose box is
        // at most `60rem` wide and centered).
        let p = match self.page {
            Page::About => {
                let w = content.w.min(r(60.0));
                content = Rect::new(content.x + (content.w - w) / 2.0, content.y, w, content.h);
                0.0
            }
            Page::Changelog => {
                // `max-width: 80rem`, centered by the flex container.
                let w = content.w.min(r(80.0));
                content = Rect::new(content.x + (content.w - w) / 2.0, content.y, w, content.h);
                r(1.0)
            }
            _ => r(1.0),
        };
        // `::-webkit-scrollbar { width: 0.6rem }`, in whole pixels, when
        // the content overflows.
        let bar_w = if overflow { r(0.6).round() } else { 0.0 };
        let scrollbar = Rect::new(content.x + content.w - bar_w, content.y, bar_w, content.h);
        let inner = Rect::new(
            content.x + p,
            content.y + p,
            content.w - 2.0 * p - bar_w,
            content.h - 2.0 * p,
        );
        Layout {
            back,
            title_x,
            title_top,
            content,
            inner,
            scrollbar,
        }
    }

    /// The layout with the scrollbar if the content needs it.
    fn full_layout(&self, canvas: &Canvas, ui: &Ui) -> (Layout, f32) {
        let l = self.layout(ui, false);
        let h = self.content_height(canvas, ui, &l);
        if h > l.content.h + 0.5 {
            let l = self.layout(ui, true);
            let h = self.content_height(canvas, ui, &l);
            (l, h)
        } else {
            (l, h)
        }
    }

    /// The height of everything in the scrolling box (its scroll height).
    fn content_height(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> f32 {
        match self.page {
            Page::Keybindings => {
                let (_, bottom) = self.keybinding_rows(canvas, ui, l);
                bottom - l.content.y + ui.r(1.0)
            }
            Page::Mods => ui.r(2.1) + 2.0 * ui.r(1.0),
            Page::About => {
                let (logo, text_top) = about_head(ui, l);
                let lines = about_lines(canvas, ui, l.inner.w - 2.0 * ui.r(1.0));
                let _ = logo;
                text_top + lines.len() as f32 * ui.r(1.7) + ui.r(1.0) - l.content.y
            }
            Page::Changelog => {
                let cl = self.changelog_layout(canvas, ui, l);
                l.inner.y - l.content.y + cl.height + ui.r(1.0)
            }
        }
    }

    /// The changelog laid out at `l`'s width (kept until that changes).
    fn changelog_layout(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> Rc<ChangelogLayout> {
        let key = (l.inner.w, ui.r(1.0));
        if let Some(cl) = &*self.changelog_layout.borrow()
            && cl.key == key
        {
            return cl.clone();
        }
        let r = |v: f32| ui.r(v);
        let font = &canvas.assets.font;
        // A line box's extent above and below the baseline for an inline
        // box of `size` and `line_h` (half-leading on both sides).
        let extent = |size: f32, line_h: f32| {
            let line_h = layout_unit(line_h);
            let (asc, desc) = font.dom_line_metrics(size);
            let half = ((line_h - (asc + desc)) / 2.0).floor();
            (asc + half, line_h - asc - half)
        };
        // `.entry`'s line: its strut (the body's font, 1.6rem on a 2.1rem
        // line), `.version` (Heading) and `.date` (PlainText).
        let (sa, sd) = extent(r(1.6), r(2.1));
        let (va, vd) = extent(r(1.9), r(2.1));
        let (da, dd) = extent(r(1.3), r(1.7));
        let above = sa.max(va).max(da);
        let header_h = above + sd.max(vd).max(dd);
        // `.entry { padding: 20px }`, `.changes { padding-left: 2rem }`.
        let text_w = l.inner.w - 40.0 - r(2.0);
        let mut y = 0.0;
        let mut entries = Vec::new();
        for entry in &self.changelog {
            let top = y;
            let mut item_y = top + 20.0 + header_h;
            let mut items = Vec::new();
            for words in &entry.items {
                let lines = lay_out_words(canvas, ui, words, text_w);
                let h = lines.len() as f32 * layout_unit(r(1.7));
                items.push((item_y, lines));
                item_y += h;
            }
            y = item_y + 20.0;
            entries.push(EntryLayout {
                top,
                header_h,
                baseline: above,
                items,
            });
        }
        let cl = Rc::new(ChangelogLayout {
            key,
            entries,
            height: y,
        });
        *self.changelog_layout.borrow_mut() = Some(cl.clone());
        cl
    }

    fn max_scroll(&self, canvas: &Canvas, ui: &Ui) -> f32 {
        let (l, h) = self.full_layout(canvas, ui);
        (h - l.content.h).max(0.0)
    }

    /// The keybinding page's `.topEntries`: the hint box (and its lines)
    /// and the reset button.
    fn top_entries(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> (Rect, Vec<String>, Rect) {
        let r = |v: f32| ui.r(v);
        let label = t("keybindings.resetKeybindings").to_uppercase();
        // `.styledButton`: `1.4rem` text, `0.3rem 1rem` padding.
        let button_w = canvas.measure(S, &label, r(1.4), false) + r(2.0);
        let hint_w = l.inner.w - button_w - r(0.5);
        let lines = wrap(
            canvas,
            &t("keybindings.hint"),
            r(1.3),
            false,
            hint_w - r(2.0),
        );
        let hint_h = lines.len().max(1) as f32 * r(1.7) + r(1.2);
        // The grid row stretches the button to the hint's height.
        let row_h = hint_h.max(r(2.4));
        let hint = Rect::new(l.inner.x, l.inner.y, hint_w, row_h);
        let button = Rect::new(l.inner.x + l.inner.w - button_w, l.inner.y, button_w, row_h);
        (hint, lines, button)
    }

    /// Every category label and entry with its top (unscrolled), and the
    /// bottom of the last entry.
    fn keybinding_rows(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> (Vec<Row>, f32) {
        let r = |v: f32| ui.r(v);
        let (hint, _, _) = self.top_entries(canvas, ui, l);
        let mut rows = Vec::new();
        // `.topEntries`' `1rem` margin collapses into the label's `1.5rem`.
        let mut y = hint.y + hint.h;
        for (ci, cat) in keymap::CATEGORIES.iter().enumerate() {
            y += r(1.5);
            rows.push(Row::Label(ci, y));
            y += r(2.1) + r(1.5);
            let mut first = true;
            for (i, m) in keymap::KEYMAPPINGS.iter().enumerate() {
                if m.category != *cat {
                    continue;
                }
                // The first entry's `0.2rem` margin collapses into the
                // label's.
                if !first {
                    y += r(0.2);
                }
                first = false;
                rows.push(Row::Entry(i, y));
                y += Self::entry_h(ui);
            }
        }
        (rows, y)
    }

    /// An `.entry`: `0.2rem` padding, a `2.1rem` line and its `0.1rem`
    /// border (which a browser draws at least one, whole, pixel thick).
    fn entry_h(ui: &Ui) -> f32 {
        ui.r(0.2) + ui.r(2.1) + Self::border_w(ui)
    }

    fn border_w(ui: &Ui) -> f32 {
        ui.r(0.1).floor().max(1.0)
    }

    /// An entry's mapping and buttons (`1fr 10rem auto auto`, `0.4rem`
    /// gaps; a button is `1.5rem` with `1rem` padding each side).
    fn entry_columns(ui: &Ui, l: &Layout, top: f32) -> (Rect, Rect, Rect, Rect) {
        let r = |v: f32| ui.r(v);
        let y = top + r(0.2);
        let h = r(2.1);
        let right = l.inner.x + l.inner.w;
        let reset = Rect::new(right - r(3.5), y, r(3.5), h);
        let edit = Rect::new(reset.x - r(0.4) - r(3.5), y, r(3.5), h);
        let mapping = Rect::new(edit.x - r(0.4) - r(10.0), y, r(10.0), h);
        let title = Rect::new(l.inner.x, y, mapping.x - r(0.4) - l.inner.x, h);
        (title, mapping, edit, reset)
    }

    fn thumb(&self, l: &Layout, content: f32) -> Option<Rect> {
        if content <= l.content.h || l.scrollbar.w == 0.0 {
            return None;
        }
        let h = (l.content.h * l.content.h / content).max(l.scrollbar.w);
        let max = content - l.content.h;
        let y = l.content.y + self.scroll / max * (l.content.h - h);
        Some(Rect::new(l.scrollbar.x, y, l.scrollbar.w, h))
    }

    fn target_at(&self, canvas: &Canvas, pos: [f32; 2]) -> Option<Target> {
        let ui = Ui::new(canvas.camera.viewport);
        let (l, content) = self.full_layout(canvas, &ui);
        let inside = |r: &Rect| r.contains(pos[0], pos[1]);
        // The whole `h1` (button and title) goes back.
        let title_w = canvas.measure(S, &self.title().to_uppercase(), ui.r(2.5), false);
        let header = Rect::new(l.back.x, l.back.y, l.title_x + title_w - l.back.x, l.back.h);
        if inside(&l.back) || inside(&header) {
            return Some(Target::Back);
        }
        if let Some(t) = self.thumb(&l, content)
            && inside(&t)
        {
            return Some(Target::ScrollThumb);
        }
        if !inside(&l.content) {
            return None;
        }
        let dy = -self.scroll;
        let shift = |r: Rect| Rect::new(r.x, r.y + dy, r.w, r.h);
        match self.page {
            Page::Keybindings => {
                let (_, _, button) = self.top_entries(canvas, &ui, &l);
                if inside(&shift(button)) {
                    return Some(Target::ResetAll);
                }
                let (rows, _) = self.keybinding_rows(canvas, &ui, &l);
                for row in rows {
                    if let Row::Entry(i, top) = row {
                        let (_, _, edit, reset) = Self::entry_columns(&ui, &l, top);
                        let m = keymap::KEYMAPPINGS[i];
                        // `.disabled`: `pointer-events: none`.
                        if inside(&shift(edit)) && !m.builtin {
                            return Some(Target::Edit(i));
                        }
                        if inside(&shift(reset))
                            && !m.builtin
                            && keymap::override_of(m.id).is_some()
                        {
                            return Some(Target::ResetOne(i));
                        }
                    }
                }
                None
            }
            Page::Mods => None,
            Page::About | Page::Changelog => self
                .link_boxes(canvas, &ui, &l)
                .into_iter()
                .find(|(_, rect)| inside(rect))
                .map(|(link, _)| Target::Link(link)),
        }
    }

    /// Every link's run boxes on screen (scrolled), with its index.
    fn link_boxes(&self, canvas: &Canvas, ui: &Ui, l: &Layout) -> Vec<(usize, Rect)> {
        let dy = -self.scroll;
        let line_h = ui.r(1.7);
        let mut out = Vec::new();
        let mut add = |lines: &[Vec<Placed>], x0: f32, top: f32| {
            for (k, line) in lines.iter().enumerate() {
                let y = top + k as f32 * line_h;
                for p in line {
                    if let Some(link) = p.run.link {
                        out.push((link, Rect::new(x0 + p.x, y, p.w, line_h)));
                    }
                }
            }
        };
        match self.page {
            Page::About => {
                let (_, text_top) = about_head(ui, l);
                let lines = about_lines(canvas, ui, l.inner.w - 2.0 * ui.r(1.0));
                add(&lines, l.inner.x + ui.r(1.0), text_top + dy);
            }
            Page::Changelog => {
                let cl = self.changelog_layout(canvas, ui, l);
                let x0 = l.inner.x + 20.0 + ui.r(2.0);
                for e in &cl.entries {
                    for (top, lines) in &e.items {
                        add(lines, x0, l.inner.y + top + dy);
                    }
                }
            }
            _ => {}
        }
        out
    }

    // ---- input -------------------------------------------------------------

    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], _now: f64) {
        self.mouse = Some(pos);
        if let Some((y0, s0)) = self.scroll_drag {
            let ui = Ui::new(canvas.camera.viewport);
            let (l, content) = self.full_layout(canvas, &ui);
            if let Some(t) = self.thumb(&l, content) {
                let max = content - l.content.h;
                let travel = l.content.h - t.h;
                if travel > 0.0 {
                    self.scroll = (s0 + (pos[1] - y0) * max / travel).clamp(0.0, max);
                }
            }
            return;
        }
        self.hovered = if self.dialogs.is_open() {
            None
        } else {
            self.target_at(canvas, pos)
        };
        // CE's click detectors cancel a press when the pointer leaves the
        // element: no click, even if it comes back before the release.
        if let Some(Some(p)) = self.pressed
            && self.hovered != Some(p)
        {
            self.pressed = None;
        }
    }

    pub fn mouse_left(&mut self, _now: f64) {
        self.mouse = None;
        self.hovered = None;
        if matches!(self.pressed, Some(Some(t)) if t != Target::ScrollThumb) {
            self.pressed = None;
        }
    }

    pub fn mouse_down(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        button: MouseButton,
        now: f64,
    ) -> Option<TextualAction> {
        if self.dialogs.is_open() {
            // The change keybinding dialog takes a mouse button too, unless
            // it is a left click on its button.
            if let Some(i) = self.editing {
                let on_button = button == MouseButton::Left
                    && self
                        .dialogs
                        .button_rect(canvas, 0)
                        .is_some_and(|r| r.contains(pos[0], pos[1]));
                if on_button {
                    self.dialogs.mouse_down(canvas, pos, now);
                    return None;
                }
                let code = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                };
                return self.bind(i, code);
            }
            if button == MouseButton::Left {
                self.dialogs.mouse_down(canvas, pos, now);
            }
            return None;
        }
        if button != MouseButton::Left {
            return None;
        }
        let target = self.target_at(canvas, pos);
        if target == Some(Target::ScrollThumb) {
            self.scroll_drag = Some((pos[1], self.scroll));
            return None;
        }
        // The header, the buttons and the about page's links have click
        // detectors that play the click on touchdown.
        if target.is_some() {
            audio::play(Sound::UiClick);
        }
        self.pressed = Some(target);
        None
    }

    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<TextualAction> {
        if self.scroll_drag.take().is_some() {
            self.hovered = self.target_at(canvas, pos);
            return None;
        }
        if self.dialogs.is_open() {
            let answer = self.dialogs.mouse_up(canvas, pos, now)?;
            return self.on_answer(answer.purpose, answer.button, now);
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
        let (l, _) = self.full_layout(canvas, &ui);
        if l.content.contains(pos[0], pos[1]) {
            let max = self.max_scroll(canvas, &ui);
            self.scroll = (self.scroll + dy as f32).clamp(0.0, max);
        }
    }

    pub fn key_down(&mut self, key: Key, now: f64) -> Option<TextualAction> {
        if let Some(i) = self.editing
            && self.dialogs.is_open()
        {
            // `editKeybinding`'s keydown: Escape cancels, Enter is ignored,
            // anything else becomes the binding.
            match key {
                Key::Escape => {
                    self.dialogs.close_top();
                    self.editing = None;
                }
                Key::Enter => {}
                _ => return self.bind(i, key.code()),
            }
            return None;
        }
        if self.dialogs.is_open() {
            let answer = self.dialogs.key_down(key)?;
            return self.on_answer(answer.purpose, answer.button, now);
        }
        (key == Key::Escape).then_some(TextualAction::Back)
    }

    fn click(&mut self, target: Target, now: f64) -> Option<TextualAction> {
        match target {
            Target::Back => Some(TextualAction::Back),
            Target::ResetAll => {
                self.dialogs.show_warning(
                    Purpose::ResetKeybindings,
                    &t("dialogs.resetKeybindingsConfirmation.title"),
                    &t("dialogs.resetKeybindingsConfirmation.desc"),
                    &["cancel:good", "reset:bad"],
                    now,
                );
                None
            }
            Target::Edit(i) => {
                self.dialogs.show_custom(
                    Purpose::EditKeybinding,
                    &t("dialogs.editKeybinding.title"),
                    &t("dialogs.editKeybinding.desc"),
                    &["cancel:good"],
                    now,
                );
                audio::play(Sound::DialogOk);
                self.editing = Some(i);
                None
            }
            Target::ResetOne(i) => {
                let id = keymap::KEYMAPPINGS[i].id;
                self.settings.keybinding_overrides.retain(|(k, _)| k != id);
                self.save_overrides()
            }
            Target::Link(i) => self.links.get(i).cloned().map(TextualAction::OpenUrl),
            Target::ScrollThumb => None,
        }
    }

    fn on_answer(&mut self, purpose: Purpose, button: &str, now: f64) -> Option<TextualAction> {
        match purpose {
            Purpose::EditKeybinding => {
                self.editing = None;
                None
            }
            Purpose::ResetKeybindings if button == "reset" => {
                self.settings.keybinding_overrides.clear();
                let action = self.save_overrides();
                self.dialogs.show_info(
                    Purpose::Info,
                    &t("dialogs.keybindingsResetOk.title"),
                    &t("dialogs.keybindingsResetOk.desc"),
                    now,
                );
                action
            }
            _ => None,
        }
    }

    /// `updateKeybindingOverride(id, keyCode)` and closes the dialog.
    fn bind(&mut self, index: usize, code: u16) -> Option<TextualAction> {
        let id = keymap::KEYMAPPINGS[index].id;
        let overrides = &mut self.settings.keybinding_overrides;
        match overrides.iter_mut().find(|(k, _)| k == id) {
            Some(o) => o.1 = code as f64,
            None => overrides.push((id.to_string(), code as f64)),
        }
        self.dialogs.close_top();
        self.editing = None;
        self.save_overrides()
    }

    fn save_overrides(&mut self) -> Option<TextualAction> {
        keymap::set_overrides(&self.settings.keybinding_overrides);
        if let Err(e) = self.settings.save(&self.dir) {
            eprintln!("shapez: saving the settings failed: {e}");
        }
        Some(TextualAction::KeybindingsChanged)
    }

    // ---- drawing -----------------------------------------------------------

    pub fn draw(&self, canvas: &mut Canvas, now: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let (l, content_h) = self.full_layout(canvas, &ui);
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
                content: p.content.with_alpha(FROST_PANEL_ALPHA),
                hint_bg: p.hint_bg.with_alpha(FROST_CARD_ALPHA),
                ..*p
            };
            &frosted
        } else {
            p
        };
        canvas.fill(S, Rect::new(0.0, 0.0, ui.w, ui.h), p.page);
        let mouse = self.mouse.filter(|_| !self.dialogs.is_open());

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
            &self.title().to_uppercase(),
            l.title_x,
            l.title_top,
            r(2.4),
            r(2.5),
            false,
            p.title,
            Align::Left,
        );
        if !self.dialogs.is_open() && self.pressed == Some(Some(Target::Back)) {
            let title_w = canvas.measure(S, &self.title().to_uppercase(), r(2.5), false);
            let h1 = Rect::new(l.back.x, l.back.y, l.title_x + title_w - l.back.x, l.back.h);
            crate::press::scale_drawn(canvas, header_start, h1, 0.98);
        }

        // `.content` (transparent on the about page).
        if self.page != Page::About {
            canvas.rounded_rect(S, l.content, r(0.6), p.content);
        }
        let old_clip = canvas.list.clip;
        canvas.list.clip = Some(l.content);
        let dy = -self.scroll;
        match self.page {
            Page::Keybindings => self.draw_keybindings(canvas, &ui, &l, p, dark, mouse, dy, now),
            Page::Mods => {
                // `.noModsMessage`, centered in the grid.
                text_line(
                    canvas,
                    "No mods are currently installed.",
                    l.inner.x + l.inner.w / 2.0,
                    l.inner.y + dy,
                    r(2.1),
                    r(1.6),
                    false,
                    p.text,
                    Align::Center,
                );
            }
            Page::About => self.draw_about(canvas, &ui, &l, p, dy),
            Page::Changelog => self.draw_changelog(canvas, &ui, &l, p, dy),
        }
        canvas.list.clip = old_clip;

        // `overflow-y: auto`: the scrollbar when the content overflows.
        if let Some(t) = self.thumb(&l, content_h) {
            canvas.fill(S, l.scrollbar, SCROLL_TRACK);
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

    #[allow(clippy::too_many_arguments)]
    fn draw_keybindings(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        l: &Layout,
        p: &Palette,
        dark: bool,
        mouse: Option<[f32; 2]>,
        dy: f32,
        now: f64,
    ) {
        let r = |v: f32| ui.r(v);
        let dpr = canvas.dpr;
        let px = |v: f32| (v * dpr).round().max(1.0) as u32;
        let shift = |rect: Rect| Rect::new(rect.x, rect.y + dy, rect.w, rect.h);
        let (hint, lines, button) = self.top_entries(canvas, ui, l);
        let hint = shift(hint);
        canvas.rounded_rect(S, hint, r(0.6), p.hint_bg);
        for (k, line) in lines.iter().enumerate() {
            text_line(
                canvas,
                line,
                hint.x + r(1.0),
                hint.y + r(0.6) + k as f32 * r(1.7),
                r(1.7),
                r(1.3),
                false,
                p.text,
                Align::Left,
            );
        }
        let button = shift(button);
        let held = |t: Target| !self.dialogs.is_open() && self.pressed == Some(Some(t));
        let pressed = held(Target::ResetAll);
        let b = if pressed {
            scale_rect(button, 0.98)
        } else {
            button
        };
        let hovered = self.hovered == Some(Target::ResetAll) && mouse.is_some();
        // `.styledButton:hover`: `opacity: 0.9`, eased over 0.12s.
        let a = self
            .fx
            .get(
                &Target::ResetAll,
                hovered,
                pressed,
                crate::press::Timing::STYLED,
                now,
            )
            .hover_mix(1.0, 0.9);
        canvas.rounded_rect(S, b, r(0.48) * b.w / button.w, BLUE.with_alpha(a));
        text_line(
            canvas,
            &t("keybindings.resetKeybindings").to_uppercase(),
            b.x + b.w / 2.0,
            b.y + (b.h - r(1.8) * b.w / button.w) / 2.0,
            r(1.8) * b.w / button.w,
            r(1.4) * b.w / button.w,
            false,
            Rgba::WHITE.with_alpha(a),
            Align::Center,
        );

        let (rows, _) = self.keybinding_rows(canvas, ui, l);
        let visible =
            |top: f32, h: f32| top + dy + h >= l.content.y && top + dy <= l.content.y + l.content.h;
        for row in rows {
            match row {
                Row::Label(ci, top) => {
                    if !visible(top, r(2.1)) {
                        continue;
                    }
                    let cat = keymap::CATEGORIES[ci];
                    text_line(
                        canvas,
                        &t(&format!("keybindings.categoryLabels.{cat}")).to_uppercase(),
                        l.inner.x,
                        top + dy,
                        r(2.1),
                        r(1.9),
                        false,
                        p.text,
                        Align::Left,
                    );
                }
                Row::Entry(i, top) => {
                    let h = Self::entry_h(ui);
                    if !visible(top, h) {
                        continue;
                    }
                    let m = keymap::KEYMAPPINGS[i];
                    let (title, mapping, edit, reset) = Self::entry_columns(ui, l, top);
                    text_line(
                        canvas,
                        &t(&format!("keybindings.mappings.{}", m.id)),
                        title.x,
                        title.y + dy,
                        r(2.1),
                        r(1.6),
                        false,
                        p.entry_text,
                        Align::Left,
                    );
                    text_line(
                        canvas,
                        &label_of_code(keymap::code(m.id)),
                        mapping.x + mapping.w / 2.0,
                        mapping.y + dy,
                        r(2.1),
                        r(1.6),
                        false,
                        BLUE,
                        Align::Center,
                    );
                    let changed = keymap::override_of(m.id).is_some();
                    for (rect, icon, enabled, target) in [
                        (edit, "icons/edit_key.png", !m.builtin, Target::Edit(i)),
                        (
                            reset,
                            "icons/reset_key.png",
                            !m.builtin && changed,
                            Target::ResetOne(i),
                        ),
                    ] {
                        // `.styledButton.pressed`: 98%, at once (its
                        // `opacity: 0.9` already matches the hover's).
                        let rect = shift(rect);
                        let rect = if enabled && held(target) {
                            scale_rect(rect, 0.98)
                        } else {
                            rect
                        };
                        // `background: center / 40%` of the button's box.
                        let w = rect.w * 0.4;
                        // Both icons are square.
                        let h = w;
                        if let Some(img) = canvas.assets.ui_image(icon, px(w), px(h)) {
                            let (cx, cy) = rect.center();
                            let start = canvas.list.len();
                            let opacity = if enabled { 0.9 } else { 0.1 };
                            canvas.sprite(
                                S,
                                &img,
                                Rect::new(cx - w / 2.0, cy - h / 2.0, w, h),
                                Rgba::WHITE.with_alpha(opacity),
                            );
                            if dark {
                                canvas.list.invert_from(start);
                            }
                        }
                    }
                    // `border-bottom: 0.1rem dotted`: one-pixel dots with
                    // gaps as wide, drawn here at half strength.
                    let bw = Self::border_w(ui);
                    let line = Rect::new(l.inner.x, top + dy + h - bw, l.inner.w, bw);
                    canvas.fill(S, line, p.entry_border.with_alpha(0.5));
                }
            }
        }
    }

    fn draw_about(&self, canvas: &mut Canvas, ui: &Ui, l: &Layout, p: &Palette, dy: f32) {
        let r = |v: f32| ui.r(v);
        let dpr = canvas.dpr;
        let px = |v: f32| (v * dpr).round().max(1.0) as u32;
        let (logo, text_top) = about_head(ui, l);
        let logo = Rect::new(logo.x, logo.y + dy, logo.w, logo.h);
        if let Some(img) = canvas
            .assets
            .res_image("res/logo.png", px(logo.w), px(logo.h))
        {
            canvas.sprite(S, &img, logo, Rgba::WHITE);
        }
        let x0 = l.inner.x + r(1.0);
        let lines = about_lines(canvas, ui, l.inner.w - 2.0 * r(1.0));
        for (k, line) in lines.iter().enumerate() {
            let y = text_top + k as f32 * r(1.7) + dy;
            for placed in line {
                let color = if placed.run.link.is_some() {
                    BLUE
                } else {
                    p.text
                };
                text_line(
                    canvas,
                    &placed.run.text,
                    x0 + placed.x,
                    y,
                    r(1.7),
                    r(1.3),
                    false,
                    color,
                    Align::Left,
                );
            }
        }
    }

    fn draw_changelog(&self, canvas: &mut Canvas, ui: &Ui, l: &Layout, p: &Palette, dy: f32) {
        let r = |v: f32| ui.r(v);
        let cl = self.changelog_layout(canvas, ui, l);
        let x = l.inner.x + 20.0;
        let x0 = x + r(2.0);
        let (clip_top, clip_bottom) = (l.content.y, l.content.y + l.content.h);
        for (entry, e) in self.changelog.iter().zip(&cl.entries) {
            let top = l.inner.y + e.top + dy;
            let bottom = e
                .items
                .last()
                .map_or(top + 20.0 + e.header_h, |(t, lines)| {
                    l.inner.y + t + dy + lines.len() as f32 * layout_unit(r(1.7))
                });
            if bottom < clip_top || top > clip_bottom {
                continue;
            }
            // `.version`, then `.date` with its `" | "` (`::before`).
            let baseline = top + 20.0 + e.baseline;
            canvas.text(
                S,
                entry.version,
                x,
                baseline,
                r(1.9),
                false,
                p.text,
                Align::Left,
            );
            let w = canvas.measure(S, entry.version, r(1.9), false);
            let date = format!(" | {}", entry.date);
            canvas.text(S, &date, x + w, baseline, r(1.3), false, DATE, Align::Left);
            for (item_top, lines) in &e.items {
                let item_top = l.inner.y + item_top + dy;
                // The `disc` marker, outside, as Chrome draws a symbol
                // marker (`list_marker.cc`): a circle `(A·2/3 + 1) / 2`
                // across for the font's whole-pixel ascent `A`, its box
                // `A·2/3 + 8` left of the text, 1 px in and
                // `3·(A − A·2/3) / 2` down from the ascent's top.
                let (asc, _) = canvas.assets.font.dom_line_metrics(r(1.3));
                let a = asc as i32;
                let offset = a * 2 / 3;
                let bullet = ((offset + 1) / 2) as f32;
                let baseline =
                    canvas
                        .assets
                        .font
                        .dom_baseline(item_top, layout_unit(r(1.7)), r(1.3));
                let disc = Rect::new(
                    x0 - (offset + 8) as f32 + 1.0,
                    baseline - a as f32 + (3 * (a - offset) / 2) as f32,
                    bullet,
                    bullet,
                );
                canvas.rounded_rect(S, disc, bullet / 2.0, p.text);
                for (k, line) in lines.iter().enumerate() {
                    let y = item_top + k as f32 * layout_unit(r(1.7));
                    for placed in line {
                        let color = if placed.run.link.is_some() {
                            BLUE
                        } else if placed.run.strong {
                            STRONG
                        } else {
                            p.text
                        };
                        text_line(
                            canvas,
                            &placed.run.text,
                            x0 + placed.x,
                            y,
                            r(1.7),
                            r(1.3),
                            false,
                            color,
                            Align::Left,
                        );
                    }
                }
            }
        }
    }

    /// The box of a part of the screen, for tests and tools: `back`,
    /// `reset`, `edit:<id>`, `resetOne:<id>`, `link:<i>`.
    pub fn rect(&self, canvas: &Canvas, name: &str) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let (l, _) = self.full_layout(canvas, &ui);
        let dy = -self.scroll;
        let shift = |r: Rect| Rect::new(r.x, r.y + dy, r.w, r.h);
        let entry = |id: &str| {
            let i = keymap::KEYMAPPINGS.iter().position(|m| m.id == id)?;
            let (rows, _) = self.keybinding_rows(canvas, &ui, &l);
            rows.iter().find_map(|row| match row {
                Row::Entry(k, top) if *k == i => Some(Self::entry_columns(&ui, &l, *top)),
                _ => None,
            })
        };
        match name.split_once(':') {
            None if name == "back" => Some(l.back),
            None if name == "reset" => Some(shift(self.top_entries(canvas, &ui, &l).2)),
            Some(("edit", id)) => entry(id).map(|c| shift(c.2)),
            Some(("resetOne", id)) => entry(id).map(|c| shift(c.3)),
            Some(("link", i)) => {
                let i: usize = i.parse().ok()?;
                self.link_boxes(canvas, &ui, &l)
                    .into_iter()
                    .find(|(link, _)| *link == i)
                    .map(|(_, r)| r)
            }
            _ => None,
        }
    }

    /// Scrolls the box to `y` (clamped), for tools.
    pub fn set_scroll(&mut self, canvas: &Canvas, y: f32) {
        let ui = Ui::new(canvas.camera.viewport);
        self.scroll = y.clamp(0.0, self.max_scroll(canvas, &ui));
    }
}

fn scale_rect(r: Rect, k: f32) -> Rect {
    let (cx, cy) = r.center();
    Rect::new(cx - r.w * k / 2.0, cy - r.h * k / 2.0, r.w * k, r.h * k)
}

/// `T.about.body` with its links filled in, then what shapez.rs is.
fn about_body() -> String {
    format!("{}<br><br>{}", t("about.body"), t("about.rewrite"))
        .replace("<githublink>", URL_GITHUB)
        .replace("<discordlink>", URL_DISCORD)
}

/// The about page's `.head`: the logo (`max-width: 20rem`, `2rem` padding,
/// centered) and the top of the text under it (`margin: 1rem`).
fn about_head(ui: &Ui, l: &Layout) -> (Rect, f32) {
    let r = |v: f32| ui.r(v);
    // `res/logo.png` is 710 x 180.
    let w = r(20.0).min(l.inner.w - 2.0 * r(2.0));
    let h = w * 180.0 / 710.0;
    let logo = Rect::new(l.inner.x + (l.inner.w - w) / 2.0, l.inner.y + r(2.0), w, h);
    (logo, logo.y + h + r(2.0) + r(1.0))
}

/// `about.scss`'s `a { margin: 0 0.3rem }`.
const ABOUT_LINK_MARGIN: f32 = 0.3;

/// The about text's lines, laid out `max_w` wide.
fn about_lines(canvas: &Canvas, ui: &Ui, max_w: f32) -> Vec<Vec<Placed>> {
    let words = rich_runs(&about_body(), ABOUT_LINK_MARGIN, &mut Vec::new());
    lay_out_words(canvas, ui, &words, max_w)
}

/// Rich text's lines at `PlainText` (1.3rem), `max_w` wide.
fn lay_out_words(canvas: &Canvas, ui: &Ui, words: &Words, max_w: f32) -> Vec<Vec<Placed>> {
    let size = ui.r(1.3);
    let rem = ui.r(1.0);
    let space = canvas.measure(S, " ", size, false);
    let mut lines: Vec<Vec<Placed>> = vec![Vec::new()];
    let mut x = 0.0;
    for word in words {
        let Some(word) = word else {
            lines.push(Vec::new());
            x = 0.0;
            continue;
        };
        let widths: Vec<f32> = word
            .iter()
            .map(|run| canvas.measure(S, &run.text, size, false))
            .collect();
        let word_w: f32 = word
            .iter()
            .zip(&widths)
            .map(|(run, w)| run.margin_left * rem + w + run.margin_right * rem)
            .sum();
        let line = lines.last_mut().expect("one line");
        let mut start = if line.is_empty() { 0.0 } else { x + space };
        if !line.is_empty() && start + word_w > max_w {
            lines.push(Vec::new());
            start = 0.0;
        }
        let line = lines.last_mut().expect("one line");
        let mut cx = start;
        for (run, w) in word.iter().zip(widths) {
            cx += run.margin_left * rem;
            line.push(Placed {
                run: run.clone(),
                x: cx,
                w,
            });
            cx += w + run.margin_right * rem;
        }
        x = cx;
    }
    lines
}

/// Rich markup (`<a href>`, `<strong>`, `<br>`) as words of runs, its
/// links' addresses added to `links` (run links index it). Margins are in
/// rem: `link_margin` on each side of a link, and a `<strong>`'s
/// `padding: 0.1rem 0.2rem; margin-right: 0.3rem` (changelog.scss); its
/// text is `uppercase`.
fn rich_runs(markup: &str, link_margin: f32, links: &mut Vec<String>) -> Words {
    let mut words: Words = Vec::new();
    let mut word: Vec<Run> = Vec::new();
    let mut link: Option<usize> = None;
    let mut strong = false;
    // An element edge waiting to become a margin on the next run.
    let mut pending_left = 0.0;
    // Starts a new run at the next letter (an element's edge).
    let mut split = false;
    let mut rest = markup;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<br>") {
            if !word.is_empty() {
                words.push(Some(std::mem::take(&mut word)));
            }
            words.push(None);
            rest = r;
        } else if rest.starts_with("<a ") {
            let end = rest.find('>').map_or(rest.len(), |i| i + 1);
            let tag = &rest[..end];
            let href = tag
                .split_once("href=")
                .and_then(|(_, v)| {
                    let quote = v.chars().next()?;
                    v[1..].split(quote).next()
                })
                .unwrap_or("");
            links.push(href.to_string());
            link = Some(links.len() - 1);
            pending_left += link_margin;
            split = true;
            rest = &rest[end..];
        } else if let Some(r) = rest.strip_prefix("</a>") {
            link = None;
            // The link's right margin: on its last run if the word goes on,
            // or before whatever follows.
            match word.last_mut() {
                Some(run) => run.margin_right += link_margin,
                None => pending_left += link_margin,
            }
            split = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("<strong>") {
            strong = true;
            pending_left += 0.2;
            split = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("</strong>") {
            strong = false;
            match word.last_mut() {
                Some(run) => run.margin_right += 0.2 + 0.3,
                None => pending_left += 0.2 + 0.3,
            }
            split = true;
            rest = r;
        } else {
            let c = rest.chars().next().expect("not empty");
            rest = &rest[c.len_utf8()..];
            if c.is_whitespace() {
                if !word.is_empty() {
                    words.push(Some(std::mem::take(&mut word)));
                }
                split = false;
                continue;
            }
            let text: String = if strong {
                c.to_uppercase().collect()
            } else {
                c.to_string()
            };
            match word.last_mut() {
                Some(run) if !split && pending_left == 0.0 => run.text.push_str(&text),
                _ => {
                    word.push(Run {
                        text,
                        link,
                        strong,
                        margin_left: pending_left,
                        margin_right: 0.0,
                    });
                    pending_left = 0.0;
                }
            }
            split = false;
        }
    }
    if !word.is_empty() {
        words.push(Some(word));
    }
    // A margin left pending at a space belongs to nothing visible but
    // still takes room; drop it, as it sits at a line end.
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_markup_splits_into_words_and_links() {
        let mut links = Vec::new();
        let words = rich_runs(
            "by <a href=\"https://x\" target=\"_blank\">T S</a> (me).<br><br>Hi <a href=\"y\">G</a>.",
            1.0,
            &mut links,
        );
        assert_eq!(links, vec!["https://x".to_string(), "y".to_string()]);
        type Words = Vec<Option<Vec<(String, Option<usize>, f32, f32)>>>;
        let texts: Words = words
            .into_iter()
            .map(|w| {
                w.map(|runs| {
                    runs.into_iter()
                        .map(|r| (r.text, r.link, r.margin_left, r.margin_right))
                        .collect()
                })
            })
            .collect();
        let run = |s: &str, l: Option<usize>, ml: f32, mr: f32| (s.to_string(), l, ml, mr);
        assert_eq!(
            texts,
            vec![
                Some(vec![run("by", None, 0.0, 0.0)]),
                Some(vec![run("T", Some(0), 1.0, 0.0)]),
                Some(vec![run("S", Some(0), 0.0, 1.0)]),
                Some(vec![run("(me).", None, 0.0, 0.0)]),
                None,
                None,
                Some(vec![run("Hi", None, 0.0, 0.0)]),
                Some(vec![run("G", Some(1), 1.0, 1.0), run(".", None, 0.0, 0.0)]),
            ]
        );
    }

    #[test]
    fn changelog_markup_takes_single_quoted_links_and_strong() {
        let mut links = vec!["earlier".to_string()];
        let words = rich_runs(
            "Now <strong>45 Steam</strong> - see <a target='_blank'  href='https://a/b'>here</a>!",
            0.0,
            &mut links,
        );
        assert_eq!(
            links,
            vec!["earlier".to_string(), "https://a/b".to_string()]
        );
        type Flat = Vec<Vec<(String, Option<usize>, bool, f32, f32)>>;
        let runs: Flat = words
            .into_iter()
            .map(|w| {
                w.unwrap()
                    .into_iter()
                    .map(|r| (r.text, r.link, r.strong, r.margin_left, r.margin_right))
                    .collect()
            })
            .collect();
        let run = |s: &str, l, st, ml, mr| (s.to_string(), l, st, ml, mr);
        assert_eq!(
            runs,
            vec![
                vec![run("Now", None, false, 0.0, 0.0)],
                vec![run("45", None, true, 0.2, 0.0)],
                vec![run("STEAM", None, true, 0.0, 0.5)],
                vec![run("-", None, false, 0.0, 0.0)],
                vec![run("see", None, false, 0.0, 0.0)],
                vec![
                    run("here", Some(1), false, 0.0, 0.0),
                    run("!", None, false, 0.0, 0.0)
                ],
            ]
        );
    }
}
