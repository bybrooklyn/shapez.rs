//! `HUDModalDialogs` and `Dialog` (`core/modal_dialog_elements.ts`): the
//! in-game info and warning dialogs, laid out from `dialogs.scss` and
//! `common.scss` (`.styledButton`, `kbd`).
//!
//! A dialog is a title, rich text (`<strong>`, `<br>`) and a row of
//! buttons. Each button has an id (`ok`, `cancel`, ...), a style (`good`
//! is green, `bad` red) and optional flags: `enter` and `escape` bind it to
//! a key (shown as a keycap on its corner), `timeout` locks it for a
//! second. Pressing a button closes the dialog and reports which one it
//! was, with the dialog's [`Purpose`], so the game can act on it.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::text::Align;

use crate::hud::{BODY_TEXT, DOM_BOLD, GREEN, MODAL_BG, S, Ui, layout_rich_text, text_line};
use crate::input::Key;

/// `$colorRedBright`.
const RED: Rgba = Rgba::hex(0xef5072);
/// `$colorBlueBright`: a `.styledButton` with no style class.
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
/// `$accentColorDark`: keycap text.
const KBD_TEXT: Rgba = Rgba::hex(0x7d808a);
/// How long a `timeout` button stays locked.
const TIMED_BUTTON_SECONDS: f64 = 1.0;

/// Why a dialog was shown, so the game knows what its buttons do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Nothing follows (an info dialog).
    Info,
    /// The mass selector's delete of many buildings (`ok` deletes).
    MassDelete,
    /// The mass selector's cut of many buildings (`ok` cuts).
    MassCut,
    /// The main menu's delete of a savegame (`delete` deletes).
    DeleteSavegame,
    /// The settings screen's option chooser for an enum setting.
    SettingOption,
    /// `showRestartRequiredDialog` after the language changed.
    RestartRequired,
    /// The keybindings page's "change keybinding" dialog, which takes the
    /// next key or mouse button.
    EditKeybinding,
    /// The keybindings page's "reset all" (`reset` resets).
    ResetKeybindings,
}

/// `info` or `warning` (`showInfo`, `showWarning`). The type only adds a
/// CSS class that nothing styles; it is kept for the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Warning,
}

/// One button of a dialog (`"id:style:flags"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: &'static str,
    pub style: &'static str,
    pub enter: bool,
    pub escape: bool,
    pub timeout: bool,
}

impl Button {
    /// Parses upstream's button string, e.g. `"cancel:good:escape"`.
    pub fn parse(spec: &'static str) -> Button {
        let mut parts = spec.split(':');
        let id = parts.next().unwrap_or("ok");
        let style = parts.next().unwrap_or("");
        let flags: Vec<&str> = parts.next().unwrap_or("").split('/').collect();
        Button {
            id,
            style,
            enter: flags.contains(&"enter"),
            escape: flags.contains(&"escape"),
            timeout: flags.contains(&"timeout"),
        }
    }

    /// `T.dialogs.buttons[id]`.
    pub fn label(&self) -> &'static str {
        match self.id {
            "ok" => "OK",
            "delete" => "Delete",
            "cancel" => "Cancel",
            "later" => "Later",
            "restart" => "Restart",
            "reset" => "Reset",
            "deleteGame" => "I know what I am doing",
            "viewUpdate" => "View Update",
            "showUpgrades" => "Show Upgrades",
            "showKeybindings" => "Show Keybindings",
            "retry" => "Retry",
            "continue" => "Continue",
            "playOffline" => "Play Offline",
            other => other,
        }
    }

    fn color(&self) -> Rgba {
        match self.style {
            "good" => GREEN,
            "bad" => RED,
            _ => BLUE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Dialog {
    pub purpose: Purpose,
    pub kind: Kind,
    pub title: String,
    /// `contentHTML`: text with `<strong>` and `<br>`.
    pub content: String,
    pub buttons: Vec<Button>,
    /// When it was shown (real time): its fade-in and timed buttons.
    pub shown_at: f64,
    /// `DialogOptionChooser`: the options' texts (two to a row) and which
    /// is active.
    pub options: Vec<String>,
    pub active: Option<usize>,
    /// `closeButton`: a cross in the title row; it and Escape close the
    /// dialog without an answer.
    pub close_button: bool,
}

/// Where a dialog's parts are on screen.
#[derive(Debug, Clone)]
struct Layout {
    inner: Rect,
    title_top: f32,
    content_top: f32,
    lines: Vec<Vec<crate::hud::RichFragment>>,
    buttons: Vec<Rect>,
    options: Vec<Rect>,
    close: Option<Rect>,
}

/// What a click or key on a dialog came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub purpose: Purpose,
    pub button: &'static str,
    /// The option picked (`optionSelected`), for an option chooser.
    pub option: Option<usize>,
}

/// The dialog stack. Only the top one shows its box; every open dialog
/// keeps its dimmed background.
#[derive(Debug, Clone, Default)]
pub struct Dialogs {
    pub stack: Vec<Dialog>,
    /// The button (index) under a press on the top dialog.
    pressed: Option<Option<usize>>,
    /// The dark theme: dialogs.scss's `DarkThemeOverride` colors.
    pub dark: bool,
}

impl Dialogs {
    /// `isBlockingOverlay()`.
    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    fn show(
        &mut self,
        purpose: Purpose,
        kind: Kind,
        title: &str,
        content: &str,
        buttons: &[&'static str],
        now: f64,
    ) {
        self.stack.push(Dialog {
            purpose,
            kind,
            title: title.to_string(),
            content: content.to_string(),
            buttons: buttons.iter().map(|b| Button::parse(b)).collect(),
            shown_at: now,
            options: Vec::new(),
            active: None,
            close_button: false,
        });
        self.pressed = None;
    }

    /// `showOptionChooser(title, { active, options })`.
    pub fn show_option_chooser(
        &mut self,
        purpose: Purpose,
        title: &str,
        options: Vec<String>,
        active: Option<usize>,
        now: f64,
    ) {
        self.stack.push(Dialog {
            purpose,
            kind: Kind::Info,
            title: title.to_string(),
            content: String::new(),
            buttons: Vec::new(),
            shown_at: now,
            options,
            active,
            close_button: true,
        });
        self.pressed = None;
    }

    /// `showInfo(title, text, buttons = ["ok:good"])`.
    pub fn show_info(&mut self, purpose: Purpose, title: &str, text: &str, now: f64) {
        self.show(purpose, Kind::Info, title, text, &["ok:good"], now);
    }

    /// `showWarning(title, text, buttons)`.
    pub fn show_warning(
        &mut self,
        purpose: Purpose,
        title: &str,
        text: &str,
        buttons: &[&'static str],
        now: f64,
    ) {
        self.show(purpose, Kind::Warning, title, text, buttons, now);
    }

    /// `internalShowDialog` of a `Dialog` made in place, with its own
    /// buttons (an info dialog).
    pub fn show_custom(
        &mut self,
        purpose: Purpose,
        title: &str,
        text: &str,
        buttons: &[&'static str],
        now: f64,
    ) {
        self.show(purpose, Kind::Info, title, text, buttons, now);
    }

    /// `closeDialog`: closes the top dialog with no answer.
    pub fn close_top(&mut self) {
        self.stack.pop();
        self.pressed = None;
    }

    /// `internalButtonHandler`: closes the top dialog with `button`.
    fn answer(&mut self, index: usize) -> Option<Answer> {
        let dialog = self.stack.pop()?;
        self.pressed = None;
        Some(Answer {
            purpose: dialog.purpose,
            button: dialog.buttons[index].id,
            option: None,
        })
    }

    /// What a press on the top dialog is over: a button, an option (after
    /// the buttons) or the close button (after both).
    fn target_index(dialog: &Dialog, layout: &Layout, pos: [f32; 2], now: f64) -> Option<usize> {
        let n = dialog.buttons.len();
        if let Some(i) = layout.buttons.iter().enumerate().position(|(i, b)| {
            b.contains(pos[0], pos[1]) && !Self::locked(dialog, i, now)
        }) {
            return Some(i);
        }
        // The active option has no click handler.
        if let Some(i) = layout
            .options
            .iter()
            .enumerate()
            .position(|(i, o)| o.contains(pos[0], pos[1]) && dialog.active != Some(i))
        {
            return Some(n + i);
        }
        layout
            .close
            .filter(|c| c.contains(pos[0], pos[1]))
            .map(|_| n + layout.options.len())
    }

    /// Acts on a target from `target_index`.
    fn press(&mut self, index: usize) -> Option<Answer> {
        let dialog = self.stack.last()?;
        let n = dialog.buttons.len();
        if index < n {
            return self.answer(index);
        }
        let dialog = self.stack.pop()?;
        self.pressed = None;
        if index < n + dialog.options.len() {
            return Some(Answer {
                purpose: dialog.purpose,
                button: "optionSelected",
                option: Some(index - n),
            });
        }
        // The close button: closes with no answer.
        None
    }

    /// `handleKeydown`: Enter and Escape press the buttons bound to them.
    /// Every key goes to the dialog while one is open (its input receiver
    /// is on top); `None` when nothing came of it.
    pub fn key_down(&mut self, key: Key) -> Option<Answer> {
        let dialog = self.stack.last()?;
        // `backButton` on a dialog with a close button closes it.
        if key == Key::Escape && dialog.close_button {
            self.stack.pop();
            self.pressed = None;
            return None;
        }
        let index = dialog.buttons.iter().position(|b| match key {
            Key::Enter => b.enter,
            Key::Escape => b.escape,
            _ => false,
        })?;
        self.answer(index)
    }

    fn layout(canvas: &Canvas, ui: &Ui, dialog: &Dialog) -> Layout {
        let r = |v: f32| ui.r(v);
        let pad = r(1.2);
        let content_w = r(35.0);
        let lines = layout_rich_text(canvas, &dialog.content, r(1.3), content_w);
        // `.optionParent`: two columns 0.5rem apart, each option `padding:
        // 1rem` around a line of `PlainText`.
        let rows = dialog.options.len().div_ceil(2);
        let option_h = r(2.0) + r(1.7);
        let content_h = if dialog.options.is_empty() {
            lines.len() as f32 * r(1.7)
        } else {
            rows as f32 * option_h + rows.saturating_sub(1) as f32 * r(0.5)
        };
        let buttons_h = if dialog.buttons.is_empty() {
            0.0
        } else {
            r(1.5) + r(2.1) + r(1.0)
        };
        let h = pad + r(2.1) + r(1.0) + content_h + buttons_h + pad;
        let w = content_w + 2.0 * pad;
        let inner = Rect::new(
            ((ui.w - w) / 2.0).max(0.0),
            ((ui.h - h) / 2.0).max(0.0),
            w,
            h,
        );
        let title_top = inner.y + pad;
        let content_top = title_top + r(2.1) + r(1.0);
        // Buttons: flex-end, each `min-width: 6rem` of content plus
        // `padding: 0.5rem 1.5rem`, 0.8rem apart.
        let buttons_top = content_top + content_h + r(1.5);
        let mut x = inner.x + inner.w - pad;
        let mut buttons = Vec::new();
        for b in dialog.buttons.iter().rev() {
            let text_w = canvas.measure(S, &b.label().to_uppercase(), r(1.6), DOM_BOLD);
            let bw = text_w.max(r(6.0)) + r(3.0);
            x -= bw;
            buttons.push(Rect::new(x, buttons_top, bw, r(2.1) + r(1.0)));
            x -= r(0.8);
        }
        buttons.reverse();
        let col_w = (content_w - r(0.5) - r(0.5)) / 2.0;
        let options = (0..dialog.options.len())
            .map(|i| {
                Rect::new(
                    inner.x + pad + (i % 2) as f32 * (col_w + r(0.5)),
                    content_top + (i / 2) as f32 * (option_h + r(0.5)),
                    col_w,
                    option_h,
                )
            })
            .collect();
        // `.closeButton`: 2rem, centered in the title row.
        let close = dialog.close_button.then(|| {
            Rect::new(
                inner.x + inner.w - pad - r(2.0),
                title_top + (r(2.1) - r(2.0)) / 2.0,
                r(2.0),
                r(2.0),
            )
        });
        Layout {
            inner,
            title_top,
            content_top,
            lines,
            buttons,
            options,
            close,
        }
    }

    fn button_at(canvas: &Canvas, dialog: &Dialog, pos: [f32; 2], now: f64) -> Option<usize> {
        let ui = Ui::new(canvas.camera.viewport);
        let layout = Self::layout(canvas, &ui, dialog);
        Self::target_index(dialog, &layout, pos, now)
    }

    /// A `timeout` button ignores the mouse for its first second
    /// (`pointer-events: none`).
    fn locked(dialog: &Dialog, index: usize, now: f64) -> bool {
        dialog.buttons[index].timeout && now - dialog.shown_at < TIMED_BUTTON_SECONDS
    }

    /// A press while a dialog is open: it always takes it (the dialog
    /// covers the screen). Returns whether a dialog was open.
    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> bool {
        let Some(dialog) = self.stack.last() else {
            return false;
        };
        self.pressed = Some(Self::button_at(canvas, dialog, pos, now));
        true
    }

    /// A release: a button pressed and released over it answers the
    /// dialog (`ClickDetector`).
    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<Answer> {
        let pressed = self.pressed.take()??;
        let dialog = self.stack.last()?;
        if Self::button_at(canvas, dialog, pos, now) == Some(pressed) {
            self.press(pressed)
        } else {
            None
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, mouse: Option<[f32; 2]>, now: f64) {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        for (i, dialog) in self.stack.iter().enumerate() {
            let t = (now - dialog.shown_at) as f32;
            // The 0.12 s entrance: the background fades in from
            // transparent while the whole element goes from 0.5 opacity.
            let k = (t / 0.12).clamp(0.0, 1.0);
            // Dark: rgba(lightness($darkModeGameBackground, -5%), 0.9).
            let modal = if self.dark { Rgba::from_rgba(72, 76, 88, 0.9) } else { MODAL_BG };
            let bg_alpha = modal.0[3] * k * (0.5 + 0.5 * k);
            let top = i + 1 == self.stack.len();
            if top {
                // `.ingameDialog.visible { backdrop-filter: blur(0.3rem) }`:
                // only the dialog on top is `.visible`.
                canvas.backdrop_blur(Rect::new(0.0, 0.0, ui.w, ui.h), r(0.3));
            }
            canvas.fill(
                S,
                Rect::new(0.0, 0.0, ui.w, ui.h),
                modal.with_alpha(bg_alpha / modal.0[3]),
            );
            if !top {
                // Hidden under a newer dialog: only its background shows.
                continue;
            }
            // `.dialogInner` fades in over 0.2 s.
            let o = (t / 0.2).clamp(0.0, 1.0) * (0.5 + 0.5 * k);
            self.draw_inner(canvas, &ui, dialog, mouse, now, o);
        }
    }

    fn draw_inner(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        dialog: &Dialog,
        mouse: Option<[f32; 2]>,
        now: f64,
        opacity: f32,
    ) {
        let r = |v: f32| ui.r(v);
        let dark = self.dark;
        let layout = Self::layout(canvas, ui, dialog);
        let inner = layout.inner;
        // box-shadow: 0 0.5rem 1.5rem rgba(0, 0, 0, 0.1)
        let (shadow, margin) = canvas.assets.box_shadow(inner.w, inner.h, r(0.6), 0.0, r(1.5), r(0.5));
        canvas.sprite(
            S,
            &shadow,
            Rect::new(
                inner.x - margin,
                inner.y + r(0.5) - margin,
                shadow.w as f32,
                shadow.h as f32,
            ),
            Rgba::from_rgba(0, 0, 0, 0.1 * opacity),
        );
        // Dark: lightness($darkModeControlsBackground, -5%).
        let inner_bg = if dark { Rgba::from_rgba(61, 64, 74, 1.0) } else { Rgba::WHITE };
        canvas.rounded_rect(S, inner, r(0.6), inner_bg.with_alpha(opacity));
        let x0 = inner.x + r(1.2);
        let text = BODY_TEXT.with_alpha(opacity);
        // The title (with the close button) is inverted in the dark theme.
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &dialog.title.to_uppercase(),
            x0,
            layout.title_top,
            r(2.1),
            r(1.9),
            false,
            text,
            Align::Left,
        );
        if dark {
            canvas.list.invert_from(title_start);
        }
        // `.content`: #aaa in the dark theme.
        let content = if dark { Rgba::hex(0xaaaaaa) } else { BODY_TEXT };
        let text = content.with_alpha(opacity);
        for (n, line) in layout.lines.iter().enumerate() {
            let top = layout.content_top + n as f32 * r(1.7);
            for frag in line {
                text_line(
                    canvas,
                    &frag.text,
                    x0 + frag.x,
                    top,
                    r(1.7),
                    r(1.3),
                    DOM_BOLD && frag.bold,
                    text,
                    Align::Left,
                );
            }
        }
        for (i, (label, rect)) in dialog.options.iter().zip(&layout.options).enumerate() {
            let hover = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
            let active = dialog.active == Some(i);
            let (bg, fg) = if active {
                (BLUE, Rgba::WHITE)
            } else if hover {
                (if dark { Rgba::from_rgba(83, 88, 102, 1.0) } else { Rgba::hex(0xe7e7e7) }, content)
            } else {
                (if dark { Rgba::from_rgba(72, 76, 88, 1.0) } else { Rgba::hex(0xeeeeee) }, content)
            };
            canvas.rounded_rect(S, *rect, r(0.6), bg.with_alpha(opacity));
            text_line(
                canvas,
                label,
                rect.x + r(1.0),
                rect.y + r(1.0),
                r(1.7),
                r(1.3),
                false,
                fg.with_alpha(opacity),
                Align::Left,
            );
        }
        if let Some(close) = layout.close {
            // `icons/close.png` at 80%, 0.7 opacity (0.4 on hover).
            let hover = mouse.is_some_and(|m| close.contains(m[0], m[1]));
            let a = if hover { 0.4 } else { 0.7 };
            let size = close.w * 0.8;
            let px = (size * canvas.dpr).round() as u32;
            let start = canvas.list.len();
            if let Some(icon) = canvas.assets.ui_image("icons/close.png", px, px) {
                canvas.sprite(
                    S,
                    &icon,
                    Rect::new(
                        close.x + (close.w - size) / 2.0,
                        close.y + (close.h - size) / 2.0,
                        size,
                        size,
                    ),
                    Rgba::WHITE.with_alpha(a * opacity),
                );
            }
            if dark {
                canvas.list.invert_from(start);
            }
        }
        for (i, (b, rect)) in dialog.buttons.iter().zip(&layout.buttons).enumerate() {
            let hover = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
            let locked = Self::locked(dialog, i, now);
            let o = opacity * if hover && !locked { 0.9 } else { 1.0 };
            canvas.rounded_rect(S, *rect, r(0.48), b.color().with_alpha(o));
            text_line(
                canvas,
                &b.label().to_uppercase(),
                rect.x + rect.w / 2.0,
                rect.y + r(0.5),
                r(2.1),
                r(1.6),
                false,
                Rgba::WHITE.with_alpha(o),
                Align::Center,
            );
            if b.enter || b.escape {
                // `kbd`: bottom -0.25rem, right -0.2rem.
                let label = if b.enter { Key::Enter } else { Key::Escape }.label();
                let kw = (canvas.measure(S, &label, r(0.9), false) + r(0.6)).max(r(1.2));
                let kbd = Rect::new(
                    rect.x + rect.w + r(0.2) - kw,
                    rect.y + rect.h + r(0.25) - r(1.2),
                    kw,
                    r(1.2),
                );
                canvas.rounded_rect(S, kbd, r(0.3), Rgba::WHITE.with_alpha(o));
                text_line(
                    canvas,
                    &label,
                    kbd.x + kbd.w / 2.0,
                    kbd.y + r(0.15) - (r(1.1) - r(0.85)) / 2.0,
                    r(1.1),
                    r(0.9),
                    false,
                    KBD_TEXT.with_alpha(o),
                    Align::Center,
                );
            }
            if locked {
                // `.timedButton::after`: a white wipe from the right,
                // full width to none over a second.
                let k = ((now - dialog.shown_at) / TIMED_BUTTON_SECONDS) as f32;
                let w = rect.w * (1.0 - k.clamp(0.0, 1.0));
                canvas.fill(
                    S,
                    Rect::new(rect.x + rect.w - w, rect.y, w, rect.h),
                    Rgba::from_rgba(255, 255, 255, 0.6 * o),
                );
            }
        }
    }

    /// The rectangle of the top dialog's `index`th button (for tests and
    /// tools).
    pub fn button_rect(&self, canvas: &Canvas, index: usize) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).buttons.get(index).copied()
    }

    /// The box of the top dialog's `index`th option.
    pub fn option_rect(&self, canvas: &Canvas, index: usize) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).options.get(index).copied()
    }

    /// The top dialog's close button.
    pub fn close_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).close
    }

    /// The top dialog's box.
    pub fn inner_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Some(Self::layout(canvas, &ui, dialog).inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_parse_upstreams_strings() {
        let b = Button::parse("cancel:good:escape");
        assert_eq!((b.id, b.style, b.escape, b.enter), ("cancel", "good", true, false));
        let b = Button::parse("ok:bad:enter/timeout");
        assert!(b.enter && b.timeout && !b.escape);
        assert_eq!(Button::parse("ok").style, "");
    }

    #[test]
    fn enter_and_escape_answer_the_top_dialog() {
        let mut d = Dialogs::default();
        d.show_warning(Purpose::MassDelete, "t", "x", &["cancel:good:escape", "ok:bad:enter"], 0.0);
        assert_eq!(d.key_down(Key::Space), None);
        assert!(d.is_open());
        assert_eq!(
            d.key_down(Key::Enter),
            Some(Answer { purpose: Purpose::MassDelete, button: "ok", option: None })
        );
        assert!(!d.is_open());
        d.show_info(Purpose::Info, "t", "x", 0.0);
        // An info dialog's OK has no key.
        assert_eq!(d.key_down(Key::Escape), None);
        assert_eq!(d.key_down(Key::Enter), None);
    }
}
