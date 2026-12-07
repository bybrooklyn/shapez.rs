//! `HUDStatistics`: the statistics dialog G and the menu's stats button open
//! (`statistics.js`, `statistics_handle.js`, `statistics.scss`).
//!
//! A list of every shape produced, delivered or stored, each with its
//! rate (or count) and, in the detailed view, a graph of the last 98
//! analytics slices. Pinned shapes come first; then the biggest numbers, or
//! the shape keys when unsorted. The list is rebuilt once a second of game
//! time; counters and graphs follow the analytics every frame.

use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::format::format_big_number;
use shapez_render::image::Image;
use shapez_render::strings::statistics as T;
use shapez_render::text::Align;
use shapez_sim::World;
use shapez_sim::analytics::{
    ANALYTICS_SLICE_DURATION_SECONDS, DataSource, STATISTICS_GRAPH_SLICES,
};
use shapez_sim::save::SaveExtras;
use shapez_sim::shape::Shape;
use tiny_skia::{FillRule, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::hud::{
    BODY_TEXT, DARK_CONTROLS_BG, DARK_DIALOG_BG, DARK_MODAL_BG, Hud, MODAL_BG, S, Ui, text_line,
};

/// `enumDisplayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Icons,
    Detailed,
}

/// `statisticsUnitsSeconds`, in its key order.
const UNITS: [f64; 3] = [1.0, 60.0, 3600.0];

/// The data source buttons, left to right.
const SOURCES: [DataSource; 3] = [
    DataSource::Produced,
    DataSource::Delivered,
    DataSource::Stored,
];

/// `filterHeader button { background-color: #44484a }`.
const BUTTON_BG: Rgba = Rgba::hex(0x44484a);
const COUNTER: Rgba = Rgba::hex(0x55595a);
const MUTED: Rgba = Rgba::hex(0xaaaaaa);
const ROW_BG: Rgba = Rgba::hex(0xf4f4f4);
const PINNED_BG: Rgba = Rgba::hex(0xe3e5e9);
const GRAPH_FILL: [u8; 3] = [0xbe, 0xe0, 0xdb];
const GRAPH_STROKE: [u8; 3] = [0x66, 0xcc, 0xbc];
/// The graph canvas in CSS pixels before `statisticsGraphDpi`.
const GRAPH_W: f32 = 270.0;
const GRAPH_H: f32 = 40.0;
/// At most this many handles are shown.
const MAX_ENTRIES: usize = 200;

/// Something in the dialog the mouse can press.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Close,
    Source(usize),
    IterateUnit,
    Sorted,
    Detailed,
    Icons,
    /// The scrollbar thumb, grabbed at this offset from its top.
    Thumb(f32),
    /// The scrollbar track: pages up (-1) or down (1).
    Track(f32),
    /// Anything else on the overlay.
    Blocker,
}

/// The four display buttons, left to right.
const DISPLAY_BUTTONS: [Target; 4] = [
    Target::IterateUnit,
    Target::Sorted,
    Target::Detailed,
    Target::Icons,
];

/// An opacity easing toward a new value (`transition: opacity 0.2s
/// ease-in-out`).
#[derive(Debug, Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    at: f64,
}

impl Fade {
    fn new(v: f32) -> Fade {
        Fade {
            from: v,
            to: v,
            at: f64::NEG_INFINITY,
        }
    }

    fn get(&self, now: f64) -> f32 {
        let t = (((now - self.at) / 0.2) as f32).clamp(0.0, 1.0);
        let e = crate::dialogs::ease_in_out(t);
        self.from + (self.to - self.from) * e
    }

    fn set(&mut self, to: f32, now: f64) {
        if to != self.to {
            self.from = self.get(now);
            self.to = to;
            self.at = now;
        }
    }
}

#[derive(Debug, Clone)]
pub struct Statistics {
    pub visible: bool,
    /// When it was last shown (real time), for the overlay's fade-in.
    shown_at: f64,
    source: DataSource,
    mode: DisplayMode,
    sorted: bool,
    /// Index into [`UNITS`].
    unit: usize,
    /// The shape keys of the last full rerender, in display order.
    entries: Vec<String>,
    /// `lastFullRerender` (game time).
    last_full_rerender: f64,
    /// `scrollTop` of the content, in logical pixels.
    scroll: f32,
    pressed: Option<Option<Target>>,
    /// Source buttons, then display buttons.
    fades: [Fade; 7],
    /// The close button's (0) and the filter buttons' (1 to 7) hover and
    /// press transitions.
    fx: crate::press::Fx<usize>,
    /// The dark theme: statistics.scss's and dialogs.scss's
    /// `DarkThemeOverride` colors.
    pub dark: bool,
}

impl Default for Statistics {
    fn default() -> Self {
        let mut s = Statistics {
            visible: false,
            shown_at: 0.0,
            source: DataSource::Produced,
            mode: DisplayMode::Detailed,
            sorted: true,
            unit: 0,
            entries: Vec::new(),
            last_full_rerender: 0.0,
            scroll: 0.0,
            pressed: None,
            fades: [Fade::new(0.0); 7],
            fx: Default::default(),
            dark: false,
        };
        s.fades = std::array::from_fn(|i| Fade::new(s.button_opacity(i)));
        s
    }
}

/// Where everything goes for one frame.
struct Layout {
    dialog: Rect,
    title_top: f32,
    close: Rect,
    /// Source buttons, then display buttons.
    buttons: [Rect; 7],
    explanation_top: f32,
    /// The scrolling box, scrollbar included.
    content: Rect,
    /// Where the rows go: the content minus its padding and scrollbar.
    rows_w: f32,
    scrollbar: Rect,
}

/// `localeCompare` for shape keys (letters, digits, `-` and `:`): ICU's
/// root collation compares case-insensitively first (punctuation before
/// digits before letters), then lowercase before uppercase.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    fn primary(c: char) -> (u8, char) {
        match c {
            '-' => (0, c),
            ':' => (1, c),
            c if c.is_ascii_digit() => (2, c),
            c if c.is_ascii_alphabetic() => (3, c.to_ascii_lowercase()),
            c => (4, c),
        }
    }
    let p = a.chars().map(primary).cmp(b.chars().map(primary));
    p.then_with(|| {
        a.chars()
            .map(|c| c.is_ascii_uppercase())
            .cmp(b.chars().map(|c| c.is_ascii_uppercase()))
    })
}

impl Statistics {
    /// `isBlockingOverlay()`.
    pub fn is_blocking(&self) -> bool {
        self.visible
    }

    /// `[dataSource, displayMode, sorted, currentUnit]`, named as upstream
    /// names them (for comparing with it).
    pub fn view(&self) -> (&'static str, &'static str, bool, &'static str) {
        let mode = match self.mode {
            DisplayMode::Icons => "icons",
            DisplayMode::Detailed => "detailed",
        };
        (
            self.source.name(),
            mode,
            self.sorted,
            ["second", "minute", "hour"][self.unit],
        )
    }

    /// `show()`.
    pub fn show(&mut self, world: &World, extras: &SaveExtras, now: f64) {
        self.visible = true;
        self.shown_at = now;
        self.pressed = None;
        self.rerender_full(world, extras);
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.visible = false;
        self.pressed = None;
    }

    /// `update()`: a full rerender once a second of game time.
    pub fn update(&mut self, world: &World, extras: &SaveExtras) {
        if !self.visible {
            return;
        }
        let now = world.time.now();
        if now - self.last_full_rerender > 1.0 {
            self.last_full_rerender = now;
            self.rerender_full(world, extras);
        }
    }

    /// `rerenderFull()`: which shapes are listed, in which order.
    fn rerender_full(&mut self, world: &World, extras: &SaveExtras) {
        let mut entries: Vec<(String, i64)> = match self.source {
            DataSource::Stored => world.hub_goals.stored_shapes.entries.clone(),
            source => world.analytics.current_shape_rates_raw(source).entries,
        };
        let pinned = |key: &str| Hud::is_shape_pinned(world, extras, key);
        let sorted = self.sorted;
        entries.sort_by(|a, b| {
            let (ap, bp) = (pinned(&a.0), pinned(&b.0));
            if ap != bp {
                return if ap {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            if !sorted || a.1 == b.1 {
                return locale_compare(&b.0, &a.0);
            }
            b.1.cmp(&a.1)
        });
        entries.truncate(MAX_ENTRIES);
        self.entries = entries.into_iter().map(|(k, _)| k).collect();
    }

    fn button_opacity(&self, i: usize) -> f32 {
        let on = match i {
            0..=2 => self.source == SOURCES[i],
            3 => return 0.8,
            4 => self.sorted,
            5 => self.mode == DisplayMode::Detailed,
            _ => self.mode == DisplayMode::Icons,
        };
        if on { 1.0 } else { 0.25 }
    }

    fn refresh_fades(&mut self, now: f64) {
        for i in 0..7 {
            let o = self.button_opacity(i);
            self.fades[i].set(o, now);
        }
    }

    fn layout(&self, ui: &Ui, canvas: &Canvas) -> Layout {
        let r = |v: f32| ui.r(v);
        // `.dialogInner`: 1.2rem padding around a 50rem (+0.4rem padding)
        // wide content, centered.
        let dialog_w = r(1.2) * 2.0 + r(50.4);
        let dialog_h = r(1.2) * 2.0 + r(2.1) + r(1.0) + r(2.2) + r(0.5) + r(1.3) + r(1.0) + r(35.0);
        let dialog = Rect::new(
            (ui.w - dialog_w) / 2.0,
            (ui.h - dialog_h) / 2.0,
            dialog_w,
            dialog_h,
        );
        let x0 = dialog.x + r(1.2);
        let right = dialog.x + dialog_w - r(1.2);
        let title_top = dialog.y + r(1.2);
        let close = Rect::new(
            right - r(2.0),
            title_top + (r(2.1) - r(2.0)) / 2.0,
            r(2.0),
            r(2.0),
        );
        // `.filterHeader`: the source buttons left, the display buttons
        // right; `height: 2rem` plus `0.1rem` padding top and bottom.
        let filter_top = title_top + r(2.1) + r(1.0);
        let bh = r(2.2);
        let mut buttons = [Rect::new(0.0, 0.0, 0.0, 0.0); 7];
        let mut x = x0;
        for (i, source) in SOURCES.iter().enumerate() {
            let w =
                canvas.measure(S, &source_title(*source).to_uppercase(), r(1.4), false) + r(2.0);
            buttons[i] = Rect::new(x, filter_top, w, bh);
            x += w;
        }
        // Unit and sorted: `min-width: 3rem`, no side padding; the sorted
        // button has a 5px right margin. Detailed and icons: 1rem padding.
        let widths = [r(3.0), r(3.0), r(5.0), r(5.0)];
        let mut x = right - widths.iter().sum::<f32>() - 5.0;
        for (i, w) in widths.iter().enumerate() {
            buttons[3 + i] = Rect::new(x, filter_top, *w, bh);
            x += w + if i == 1 { 5.0 } else { 0.0 };
        }
        let explanation_top = filter_top + bh + r(0.5);
        let content_top = explanation_top + r(1.3) + r(1.0);
        let content = Rect::new(x0, content_top, r(50.4), r(35.0));
        // `overflow-y: scroll`: the 0.6rem scrollbar sits at the border,
        // outside the 0.4rem right padding.
        let scrollbar = Rect::new(content.x + content.w - r(0.6), content.y, r(0.6), content.h);
        Layout {
            dialog,
            title_top,
            close,
            buttons,
            explanation_top,
            content,
            rows_w: r(50.0) - r(0.6),
            scrollbar,
        }
    }

    /// The rows' boxes before scrolling, relative to the content's top
    /// left corner.
    fn row_rect(&self, ui: &Ui, rows_w: f32, i: usize) -> Rect {
        let r = |v: f32| ui.r(v);
        match self.mode {
            // `> div`: 4rem tall plus 1rem padding, 0.4rem apart.
            DisplayMode::Detailed => Rect::new(0.0, i as f32 * r(6.4), rows_w, r(6.0)),
            // `grid-template-columns: repeat(6, 1fr)`, `grid-auto-rows:
            // 7.3rem`, 0.3rem column gap; each 6rem plus 0.5rem padding.
            DisplayMode::Icons => {
                let w = (rows_w - 5.0 * r(0.3)) / 6.0;
                Rect::new(
                    (i % 6) as f32 * (w + r(0.3)),
                    (i / 6) as f32 * r(7.3),
                    w,
                    r(7.0),
                )
            }
        }
    }

    /// The height of everything in the content box.
    fn content_height(&self, ui: &Ui) -> f32 {
        let n = self.entries.len();
        if n == 0 {
            return 0.0;
        }
        match self.mode {
            DisplayMode::Detailed => n as f32 * ui.r(6.4) - ui.r(0.4),
            DisplayMode::Icons => n.div_ceil(6) as f32 * ui.r(7.3),
        }
    }

    fn max_scroll(&self, ui: &Ui) -> f32 {
        (self.content_height(ui) - ui.r(35.0)).max(0.0)
    }

    /// The scrollbar's thumb, when the content overflows.
    fn thumb(&self, ui: &Ui, bar: Rect) -> Option<Rect> {
        let total = self.content_height(ui);
        if total <= bar.h {
            return None;
        }
        let len = (bar.h * bar.h / total).max(ui.r(1.5)).min(bar.h);
        let max = self.max_scroll(ui);
        let pos = if max > 0.0 {
            self.scroll.min(max) / max
        } else {
            0.0
        };
        Some(Rect::new(bar.x, bar.y + (bar.h - len) * pos, bar.w, len))
    }

    fn target_at(&self, ui: &Ui, layout: &Layout, pos: [f32; 2]) -> Target {
        let [x, y] = pos;
        if layout.close.contains(x, y) {
            return Target::Close;
        }
        for (i, b) in layout.buttons.iter().enumerate() {
            if b.contains(x, y) {
                return match i {
                    0..=2 => Target::Source(i),
                    _ => DISPLAY_BUTTONS[i - 3],
                };
            }
        }
        if layout.scrollbar.contains(x, y)
            && let Some(thumb) = self.thumb(ui, layout.scrollbar)
        {
            if thumb.contains(x, y) {
                return Target::Thumb(y - thumb.y);
            }
            return Target::Track(if y < thumb.y { -1.0 } else { 1.0 });
        }
        Target::Blocker
    }

    /// A press while open: the overlay covers the screen, so it takes it.
    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2]) -> bool {
        if !self.visible {
            return false;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let layout = self.layout(&ui, canvas);
        let target = self.target_at(&ui, &layout, pos);
        if !matches!(
            target,
            Target::Track(_) | Target::Thumb(_) | Target::Blocker
        ) {
            crate::audio::play(crate::audio::Sound::UiClick);
        }
        if let Target::Track(dir) = target {
            // A click on the track scrolls a page toward it.
            let page = (layout.content.h * 0.875).max(layout.content.h - 40.0);
            self.scroll = (self.scroll + dir * page).clamp(0.0, self.max_scroll(&ui));
        }
        self.pressed = Some(Some(target));
        true
    }

    /// Mouse movement: drags a grabbed scrollbar thumb; leaving a held
    /// button cancels its press (`ClickDetector`'s `mouseout`).
    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2]) {
        let ui = Ui::new(canvas.camera.viewport);
        let layout = self.layout(&ui, canvas);
        let Some(Some(Target::Thumb(grab))) = self.pressed else {
            if let Some(Some(held)) = self.pressed
                && !matches!(held, Target::Track(_) | Target::Blocker)
                && self.target_at(&ui, &layout, pos) != held
            {
                self.pressed = None;
            }
            return;
        };
        let Some(thumb) = self.thumb(&ui, layout.scrollbar) else {
            return;
        };
        let room = layout.scrollbar.h - thumb.h;
        if room > 0.0 {
            let t = ((pos[1] - grab - layout.scrollbar.y) / room).clamp(0.0, 1.0);
            self.scroll = t * self.max_scroll(&ui);
        }
    }

    /// A release over the target that was pressed clicks it (`trackClicks`).
    pub fn mouse_up(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        world: &World,
        extras: &SaveExtras,
        now: f64,
    ) {
        let Some(Some(pressed)) = self.pressed.take() else {
            return;
        };
        let ui = Ui::new(canvas.camera.viewport);
        let layout = self.layout(&ui, canvas);
        if self.target_at(&ui, &layout, pos) != pressed {
            return;
        }
        match pressed {
            Target::Close => self.close(),
            Target::Source(i) => {
                // `setDataSource`.
                self.source = SOURCES[i];
                self.rerender_full(world, extras);
            }
            Target::IterateUnit => self.unit = (self.unit + 1) % UNITS.len(),
            Target::Sorted => {
                self.sorted = !self.sorted;
                self.rerender_full(world, extras);
            }
            Target::Detailed => {
                self.mode = DisplayMode::Detailed;
                self.rerender_full(world, extras);
            }
            Target::Icons => {
                self.mode = DisplayMode::Icons;
                self.rerender_full(world, extras);
            }
            Target::Thumb(_) | Target::Track(_) | Target::Blocker => {}
        }
        self.refresh_fades(now);
    }

    /// The wheel over the content scrolls it (`deltaY` in pixels).
    pub fn wheel(&mut self, canvas: &Canvas, pos: Option<[f32; 2]>, dy: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let layout = self.layout(&ui, canvas);
        if pos.is_some_and(|p| layout.content.contains(p[0], p[1])) {
            self.scroll = (self.scroll + dy as f32).clamp(0.0, self.max_scroll(&ui));
        }
    }

    /// The text of a handle's counter.
    fn counter(&self, world: &World, key: &str, shape: &Shape) -> String {
        match self.source {
            DataSource::Stored => format_big_number(world.hub_goals.stored_shapes.get(key) as f64),
            source => {
                let rate = world.analytics.current_shape_rate_raw(source, shape) as f64
                    / ANALYTICS_SLICE_DURATION_SECONDS;
                T::display_unit(self.unit)
                    .replace("<shapes>", &format_big_number(rate * UNITS[self.unit]))
            }
        }
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        world: &World,
        extras: &SaveExtras,
        mouse: Option<[f32; 2]>,
        now: f64,
    ) {
        if !self.visible {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let hover = |rect: &Rect| mouse.is_some_and(|m| rect.contains(m[0], m[1]));
        // `.ingameDialog`'s entrance; `o` is `.dialogInner`'s opacity.
        let (k, element, inner_fade) = crate::dialogs::entrance(now - self.shown_at);
        let o = element * inner_fade;
        let fade = |c: Rgba| c.with_alpha(o);
        let full = Rect::new(0.0, 0.0, ui.w, ui.h);
        canvas.backdrop_blur(full, r(0.3));
        let dark = self.dark;
        let modal = if dark { DARK_MODAL_BG } else { MODAL_BG };
        canvas.fill(S, full, modal.with_alpha(k * element));
        let layout = self.layout(&ui, canvas);
        let dialog = layout.dialog;

        // box-shadow: 0 0.5rem 1.5rem rgba(0, 0, 0, 0.1)
        let (shadow, margin) =
            canvas
                .assets
                .box_shadow(dialog.w, dialog.h, r(0.6), 0.0, r(1.5), r(0.5));
        canvas.sprite(
            S,
            &shadow,
            Rect::new(
                dialog.x - margin,
                dialog.y + r(0.5) - margin,
                shadow.w as f32,
                shadow.h as f32,
            ),
            Rgba::from_rgba(0, 0, 0, 0.1 * o),
        );
        let inner = if dark { DARK_DIALOG_BG } else { Rgba::WHITE };
        canvas.rounded_rect(S, dialog, r(0.6), fade(inner));
        let x0 = dialog.x + r(1.2);
        // The title and its close button are inverted in the dark theme.
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &T::title().to_uppercase(),
            x0,
            layout.title_top,
            r(2.1),
            r(1.9),
            false,
            fade(BODY_TEXT),
            Align::Left,
        );
        use crate::press::{Timing, scale_drawn};
        let held = |t: Target| self.pressed == Some(Some(t));
        // `.closeButton`: 0.7, 0.4 under the mouse over 0.2s; pressed
        // scale(0.98) at once.
        let ca = self.fx.get(
            &0,
            hover(&layout.close),
            held(Target::Close),
            Timing::SLOW_HOVER,
            now,
        );
        let close_start = canvas.list.len();
        let (cx, cy) = layout.close.center();
        canvas.named_centered(
            S,
            "ui/close",
            cx,
            cy,
            layout.close.w * 0.8,
            ca.hover_mix(0.7, 0.4) * o,
        );
        scale_drawn(canvas, close_start, layout.close, ca.scale(0.98));
        if dark {
            canvas.list.invert_from(title_start);
        }
        // Dark: lightness($darkModeControlsBackground, 10%).
        let button_bg = if dark {
            Rgba::from_rgba(95, 100, 116, 1.0)
        } else {
            BUTTON_BG
        };

        // The filter buttons: each group has its outer corners rounded.
        // CSS fades each button as a group (`opacity`): the label and icon
        // come out as white faded over the dialog, so they are drawn opaque
        // in that color over the translucent background (white on the
        // light theme's white dialog).
        let radius = r(0.6);
        for (i, rect) in layout.buttons.iter().enumerate() {
            // `.styledButton:hover` loses to the dialog's own opacities, so
            // only the press shows: scale(0.98) at once.
            let target = if i < 3 {
                Target::Source(i)
            } else {
                DISPLAY_BUTTONS[i - 3]
            };
            let ba = self
                .fx
                .get(&(i + 1), false, held(target), Timing::STYLED, now);
            let button_start = canvas.list.len();
            let alpha = self.fades[i].get(now) * o;
            let corners = match i {
                0 | 3 | 5 => [true, false, false, true],
                2 | 4 | 6 => [false, true, true, false],
                _ => [false; 4],
            };
            canvas.rounded_rect_corners(S, *rect, radius, corners, button_bg.with_alpha(alpha));
            let a = self.fades[i].get(now);
            let mix = |c: f32| c + (1.0 - c) * a;
            let fg = Rgba([mix(inner.0[0]), mix(inner.0[1]), mix(inner.0[2]), o]);
            if i < 3 {
                text_line(
                    canvas,
                    &source_title(SOURCES[i]).to_uppercase(),
                    rect.x + rect.w / 2.0,
                    rect.y + r(0.1),
                    r(1.8),
                    r(1.4),
                    false,
                    fg,
                    Align::Center,
                );
            } else {
                // `background: center / 1.5rem` (1.15rem for two of them).
                let (icon, size) = match i {
                    3 => ("icons/toggle_unit.png", r(1.5)),
                    4 => ("icons/display_sorted.png", r(1.15)),
                    5 => ("icons/display_list.png", r(1.5)),
                    _ => ("icons/display_icons.png", r(1.15)),
                };
                let px = size.round() as u32;
                if let Some(region) = canvas.assets.ui_image(icon, px, px) {
                    let (cx, cy) = rect.center();
                    canvas.sprite(
                        S,
                        &region,
                        Rect::new(cx - size / 2.0, cy - size / 2.0, size, size),
                        fg,
                    );
                }
            }
            scale_drawn(canvas, button_start, *rect, ba.scale(0.98));
        }
        // `.sourceExplanation`: `SuperSmallText`, #aaa.
        text_line(
            canvas,
            &source_description(self.source),
            x0,
            layout.explanation_top,
            r(1.3),
            r(1.0),
            false,
            fade(MUTED),
            Align::Left,
        );

        // The scrollbar: a faint track, and a thumb when there is overflow.
        let bar = layout.scrollbar;
        canvas.fill(S, bar, Rgba::from_rgba(0, 0, 0, 0.05 * o));
        if let Some(thumb) = self.thumb(&ui, bar) {
            let grabbed = matches!(self.pressed, Some(Some(Target::Thumb(_))));
            let color = if hover(&thumb) || grabbed {
                Rgba::hex(0xd8dce0)
            } else {
                Rgba::hex(0xcdd0d4)
            };
            canvas.rounded_rect(S, thumb, r(0.6), fade(color));
        }

        let content = layout.content;
        if self.entries.is_empty() {
            // `.noEntries`: centered in the box, `PlainText`, #aaa.
            text_line(
                canvas,
                &T::no_shapes_produced(),
                content.x + layout.rows_w / 2.0,
                content.y + (content.h - r(1.7)) / 2.0,
                r(1.7),
                r(1.3),
                false,
                fade(MUTED),
                Align::Center,
            );
            return;
        }
        let scroll = self.scroll.min(self.max_scroll(&ui));
        let viewport = Rect::new(content.x, content.y, content.w - bar.w, content.h);
        let saved_clip = canvas.list.clip.replace(viewport);
        for (i, key) in self.entries.iter().enumerate() {
            let rel = self.row_rect(&ui, layout.rows_w, i);
            let row = Rect::new(content.x + rel.x, content.y + rel.y - scroll, rel.w, rel.h);
            if !row.intersects(&viewport) {
                continue;
            }
            let Ok(shape) = Shape::parse(key) else {
                continue;
            };
            let pinned = Hud::is_shape_pinned(world, extras, key);
            // Dark: $darkModeControlsBackground, pinned mixed 10% with
            // $colorBlueBright.
            let bg = match (pinned, dark) {
                (true, false) => PINNED_BG,
                (false, false) => ROW_BG,
                (true, true) => Rgba::from_rgba(72, 84, 102, 1.0),
                (false, true) => DARK_CONTROLS_BG,
            };
            let counter = if dark { MUTED } else { COUNTER };
            canvas.rounded_rect(S, row, r(0.6), fade(bg));
            let text = self.counter(world, key, &shape);
            match self.mode {
                DisplayMode::Detailed => {
                    let top = row.y + r(1.0);
                    canvas.shape(S, &shape, row.x + r(1.0) + r(2.0), top + r(2.0), r(4.0), o);
                    // `canvas.graph`: 27rem x 4rem inside a 0.4rem
                    // transparent border (whole pixels), `margin-top:
                    // -0.3rem`, in the column after the icon.
                    let border = r(0.4).floor();
                    let graph = Rect::new(
                        row.x + r(1.0) + r(4.0) + r(1.5) + border,
                        top - r(0.3) + border,
                        r(27.0),
                        r(4.0),
                    );
                    self.draw_graph(canvas, world, key, graph, o);
                    // The counter is centered in the row's track, which the
                    // graph's border makes taller than 4rem.
                    let track = (r(4.0) + 2.0 * border - r(0.3)).max(r(4.0));
                    text_line(
                        canvas,
                        &text,
                        row.x + row.w - r(1.0),
                        top + (track - r(2.1)) / 2.0,
                        r(2.1),
                        r(1.9),
                        false,
                        fade(counter),
                        Align::Right,
                    );
                }
                DisplayMode::Icons => {
                    // Rows `1fr auto` with a 0.5rem gap inside 6rem: the
                    // icon centered above, the counter at the bottom right.
                    let inner_top = row.y + r(0.5);
                    let icon_area = r(6.0) - r(1.3) - r(0.5);
                    canvas.shape(
                        S,
                        &shape,
                        row.x + row.w / 2.0,
                        inner_top + icon_area / 2.0,
                        r(4.0),
                        o,
                    );
                    text_line(
                        canvas,
                        &text,
                        row.x + row.w - r(0.5),
                        inner_top + icon_area + r(0.5),
                        r(1.3),
                        r(1.0),
                        false,
                        fade(counter),
                        Align::Right,
                    );
                }
            }
        }
        canvas.list.clip = saved_clip;
    }

    /// The detailed view's graph: the last 98 finished slices.
    fn draw_graph(&self, canvas: &mut Canvas, world: &World, key: &str, rect: Rect, o: f32) {
        let values: Vec<i64> = (0..STATISTICS_GRAPH_SLICES - 2)
            .map(|i| {
                world
                    .analytics
                    .past_shape_rate(self.source, key, STATISTICS_GRAPH_SLICES - i - 2)
            })
            .collect();
        let scale = canvas.pixels_per_unit(S);
        let w = (rect.w * scale).ceil() as u32;
        let h = (rect.h * scale).ceil() as u32;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        values.hash(&mut hasher);
        let version = hasher.finish();
        let region = canvas.assets.versioned(
            &format!("statgraph/{:?}/{key}/{w}x{h}", self.source),
            version,
            || graph_image(&values, w, h),
        );
        canvas.sprite(S, &region, rect, Rgba::WHITE.with_alpha(o));
    }
}

/// Draws the graph as `HUDShapeStatisticsHandle.update` does on its canvas,
/// scaled to `w` x `h` pixels.
pub fn graph_image(values: &[i64], w: u32, h: u32) -> Image {
    let mut pixmap = Pixmap::new(w.max(1), h.max(1)).expect("graph pixmap");
    let transform = Transform::from_scale(w as f32 / GRAPH_W, h as f32 / GRAPH_H);
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f32;
    let slice_w = GRAPH_W / (STATISTICS_GRAPH_SLICES - 1) as f32;
    let mut pb = PathBuilder::new();
    pb.move_to(0.75, GRAPH_H + 5.0);
    for (i, &v) in values.iter().enumerate() {
        let y = ((1.0 - v as f32 / max) * GRAPH_H).clamp(0.75, GRAPH_H - 0.75);
        let x = i as f32 * slice_w;
        if i == 0 {
            pb.line_to(0.75, y);
        }
        pb.line_to(x, y);
        if i == values.len() - 1 {
            pb.line_to(GRAPH_W + 100.0, y);
            pb.line_to(GRAPH_W + 100.0, GRAPH_H + 5.0);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        let paint = |rgb: [u8; 3]| {
            let mut p = Paint::default();
            p.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
            p.anti_alias = true;
            p
        };
        // Canvas defaults: miter joins, a miter limit of 10.
        let stroke = Stroke {
            width: 1.5,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint(GRAPH_STROKE), &stroke, transform, None);
        pixmap.fill_path(
            &path,
            &paint(GRAPH_FILL),
            FillRule::Winding,
            transform,
            None,
        );
    }
    Image {
        width: pixmap.width(),
        height: pixmap.height(),
        data: pixmap.take(),
    }
}

fn source_title(source: DataSource) -> String {
    match source {
        DataSource::Produced => T::source_title("produced"),
        DataSource::Delivered => T::source_title("delivered"),
        DataSource::Stored => T::source_title("stored"),
    }
}

fn source_description(source: DataSource) -> String {
    match source {
        DataSource::Produced => T::source_description("produced"),
        DataSource::Delivered => T::source_description("delivered"),
        DataSource::Stored => T::source_description("stored"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::Improvements;

    #[test]
    fn shape_keys_sort_like_locale_compare() {
        // Case-insensitive first, then lowercase before uppercase;
        // punctuation before letters.
        assert_eq!(locale_compare("CuCuCuCu", "RuRuRuRu"), Ordering::Less);
        assert_eq!(locale_compare("Cu------", "CuCu----"), Ordering::Less);
        assert_eq!(locale_compare("CuCu:Cu", "CuCuCu"), Ordering::Less);
        assert_eq!(locale_compare("cu", "Cu"), Ordering::Less);
        assert_eq!(locale_compare("CrCr", "Cu"), Ordering::Less);
    }

    #[test]
    fn pinned_first_then_biggest_then_key() {
        let mut world = World::new_game(1234, 60.0, Improvements::default());
        let extras = SaveExtras::default();
        let goal = world.hub_goals.current_goal.definition.to_short_key();
        for (key, n) in [
            ("RuRuRuRu", 5),
            ("SuSuSuSu", 9),
            ("WuWuWuWu", 5),
            (goal.as_str(), 1),
        ] {
            world.hub_goals.stored_shapes.add(key, n);
        }
        let mut stats = Statistics {
            source: DataSource::Stored,
            ..Default::default()
        };
        stats.show(&world, &extras, 0.0);
        assert_eq!(
            stats.entries,
            [goal.as_str(), "SuSuSuSu", "WuWuWuWu", "RuRuRuRu"]
        );
        stats.sorted = false;
        stats.rerender_full(&world, &extras);
        assert_eq!(
            stats.entries,
            [goal.as_str(), "WuWuWuWu", "SuSuSuSu", "RuRuRuRu"]
        );
    }

    #[test]
    fn layout_matches_upstream() {
        // Measured in upstream at 1280x720 (rem 13.68).
        let ui = Ui::new([1280.0, 720.0]);
        let r = |v: f32| ui.r(v);
        let dialog_w = r(1.2) * 2.0 + r(50.4);
        let dialog_h = r(45.5);
        assert!((dialog_w - 722.28).abs() < 0.1);
        assert!((dialog_h - 622.38).abs() < 0.1);
        let stats = Statistics::default();
        let row = stats.row_rect(&ui, r(50.0) - r(0.6), 1);
        assert!((row.y - (263.52 - 175.98)).abs() < 0.1, "{}", row.y);
        assert!((row.w - 676.0).abs() < 0.3);
    }
}
