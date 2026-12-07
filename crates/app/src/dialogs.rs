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
use shapez_render::image::Image;
use shapez_render::text::Align;

use crate::audio::{self, Sound};
use crate::hud::{
    BODY_TEXT, DOM_BOLD, GREEN, MODAL_BG, RichFragment, S, Ui, layout_rich_text_kbd, text_line,
};
use crate::input::Key;
use shapez_sim::entity::EntityId;
use shapez_sim::item::Item;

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
    /// `requestRenameSavegame`: `ok` names the savegame.
    RenameSavegame,
    /// The settings screen's option chooser for an enum setting.
    SettingOption,
    /// `showRestartRequiredDialog` after the language changed.
    RestartRequired,
    /// The keybindings page's "change keybinding" dialog, which takes the
    /// next key or mouse button.
    EditKeybinding,
    /// The keybindings page's "reset all" (`reset` resets).
    ResetKeybindings,
    /// `editConstantSignal`: `ok` (or an item picked) sets the entity's
    /// signal to the answer's item; `cancel` deletes the entity again when
    /// it was just placed.
    EditConstantSignal {
        entity: EntityId,
        delete_on_cancel: bool,
    },
    /// `exportScreenshotWarning`: ok exports the base.
    ExportScreenshot,
    /// `requestSaveMarker` for a new marker: `ok` adds it.
    CreateMarker,
    /// `requestSaveMarker` for waypoint `i`: `ok` renames it, `delete`
    /// deletes it.
    EditMarker(usize),
    /// `upgradesIntroduction` after level 3: `showUpgrades` opens the shop.
    UpgradesIntroduction,
    /// `keybindingsIntroduction` after level 5: `showKeybindings` goes to
    /// the keybindings page.
    KeybindingsIntroduction,
    /// `reportPuzzle()`'s option chooser: the option is the reason.
    ReportPuzzle,
    /// `startSubmit`'s form: `ok` submits.
    SubmitPuzzle,
    /// `puzzleSubmitOk`: `ok` goes to the puzzle menu.
    PuzzleSubmitOk,
    /// `puzzleSubmitError`: `retry` opens the form again.
    PuzzleSubmitError,
    /// The main menu's `puzzlePlayRegularRecommendation`: `ok` goes on to
    /// the puzzle mode anyway.
    PuzzleRecommendation,
    /// `apiTryLogin`'s token form: `ok` logs in with the text, `cancel`
    /// fails the login.
    ApiLogin,
    /// The login's `offlineMode`: `retry` tries again in 2 s,
    /// `playOffline` goes on without a token.
    OfflineMode,
    /// The Steam sign-in wasn't accepted: its ok shows the token form again.
    ApiLoginFailed,
    /// The puzzle menu's `puzzleCreateOffline`: `continue` opens the editor
    /// anyway.
    PuzzleCreateOffline,
    /// The puzzle menu's `puzzleDelete` for puzzle `id`: `delete` deletes.
    PuzzleDelete(i64),
    /// The puzzle menu's `puzzleLoadShortKey` form: `ok` downloads the
    /// puzzle with that short key.
    LoadPuzzleKey,
}

/// `info` or `warning` (`showInfo`, `showWarning`). The type only adds a
/// CSS class that nothing styles; it is kept for the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Warning,
    /// `DialogLoading`: a spinner (and maybe a line of text) that only the
    /// code closes.
    Loading,
}

/// One button of a dialog (`"id:style:flags"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: &'static str,
    pub style: &'static str,
    pub enter: bool,
    pub escape: bool,
    pub timeout: bool,
    /// `DialogWithForm`'s `enterHandler`: Enter presses it, though it shows
    /// no keycap.
    pub enter_handler: bool,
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
            enter_handler: false,
        }
    }

    /// `T.dialogs.buttons[id]`.
    pub fn label(&self) -> String {
        // The login's own button, which upstream's markup doesn't have.
        if self.id == "steamSignIn" {
            return "Steam login".to_string();
        }
        let path = format!("dialogs.buttons.{}", self.id);
        if shapez_render::translations::has(&path) {
            shapez_render::translations::t(&path)
        } else {
            self.id.to_string()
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

/// `input[maxlength=256]`.
const INPUT_MAX_LENGTH: usize = 256;
/// The caret's blink: on and off this long (Chromium's 500 ms).
const CARET_BLINK_SECONDS: f64 = 0.5;
/// `::selection { background: $colorGreenBright }`: behind selected text
/// in the focused text box.
const SELECTION: Rgba = Rgba::hex(0x66bb6a);
/// `.content input`: background, text, and the `errored` background.
const INPUT_BG: Rgba = Rgba::hex(0xeeeeee);
const INPUT_TEXT: Rgba = Rgba::hex(0x333438);
const INPUT_ERRORED: Rgba = Rgba::from_rgba(250, 206, 206, 1.0);

/// What a form's text box accepts (`FormElementInput.validator`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validator {
    /// Anything.
    None,
    /// `parseSignalCode(entity, value) !== null`.
    SignalCode { wired: bool },
    /// A marker's name: not empty, and shorter than 71 (UTF-16 units)
    /// unless it is a shape's short key.
    MarkerName,
    /// A savegame's name: `/^[a-zA-Z0-9_\- ]{1,20}$/`, not only spaces.
    SavegameName,
    /// A puzzle's title: `/^[a-zA-Z0-9_\- ]{4,20}$/` on the trimmed text.
    PuzzleName,
    /// `ShapeDefinition.isValidShortKey(value.trim())`.
    ShortKey,
    /// `value.trim().length > 0` (the API token).
    NonEmpty,
    /// `ShapeDefinition.isValidShortKey(val) || val.startsWith("/")` (the
    /// puzzle menu's load box, which takes `/apikey` too).
    ShortKeyOrCommand,
}

impl Validator {
    fn parse(self, value: &str) -> Option<Item> {
        match self {
            Validator::None
            | Validator::MarkerName
            | Validator::SavegameName
            | Validator::PuzzleName
            | Validator::ShortKey
            | Validator::NonEmpty
            | Validator::ShortKeyOrCommand => None,
            Validator::SignalCode { wired } => {
                crate::constant_signal::parse_signal_code(value, wired)
            }
        }
    }

    fn accepts(self, value: &str) -> bool {
        match self {
            Validator::None => true,
            Validator::SignalCode { .. } => self.parse(value).is_some(),
            Validator::MarkerName => {
                let len = value.encode_utf16().count();
                len > 0
                    && (len < crate::waypoints::MAX_LABEL_LENGTH
                        || shapez_sim::shape::Shape::is_valid_short_key(value))
            }
            Validator::SavegameName => {
                (1..=20).contains(&value.chars().count())
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
                    && !value.trim().is_empty()
            }
            Validator::PuzzleName => {
                let v = value.trim();
                (4..=20).contains(&v.chars().count())
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
            }
            Validator::ShortKey => shapez_sim::shape::Shape::is_valid_short_key(value.trim()),
            Validator::NonEmpty => !value.trim().is_empty(),
            Validator::ShortKeyOrCommand => {
                shapez_sim::shape::Shape::is_valid_short_key(value) || value.starts_with('/')
            }
        }
    }
}

/// `FormElementInput`: a one-line text box with a caret and a selection
/// (as char indices), focused or not.
#[derive(Debug, Clone, PartialEq)]
pub struct TextInput {
    pub value: String,
    pub caret: usize,
    /// The other end of the selection (`caret` when nothing is selected).
    pub anchor: usize,
    pub focused: bool,
    /// When the caret last moved: its blink starts over, shown.
    pub moved_at: f64,
}

impl TextInput {
    /// The `value` attribute: `defaultValue` without `"` and `\`, cut to
    /// the `maxlength`.
    pub fn new(default: &str, now: f64) -> TextInput {
        let value: String = default
            .chars()
            .filter(|c| *c != '"' && *c != '\\')
            .take(INPUT_MAX_LENGTH)
            .collect();
        let end = value.chars().count();
        TextInput {
            value,
            caret: end,
            anchor: end,
            focused: false,
            moved_at: now,
        }
    }

    fn len(&self) -> usize {
        self.value.chars().count()
    }

    fn byte(&self, index: usize) -> usize {
        self.value
            .char_indices()
            .nth(index)
            .map_or(self.value.len(), |(b, _)| b)
    }

    /// The selection as `(start, end)`.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn selected_text(&self) -> &str {
        let (a, b) = self.selection();
        &self.value[self.byte(a)..self.byte(b)]
    }

    /// `focus()` and `select()`.
    pub fn focus_and_select(&mut self, now: f64) {
        self.focused = true;
        self.anchor = 0;
        self.caret = self.len();
        self.moved_at = now;
    }

    /// `element.value = value`: the caret goes to the end.
    pub fn set_value(&mut self, value: &str) {
        self.value = value.chars().take(INPUT_MAX_LENGTH).collect();
        self.caret = self.len();
        self.anchor = self.caret;
    }

    fn set_caret(&mut self, index: usize, extend: bool, now: f64) {
        self.caret = index.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
        self.moved_at = now;
    }

    fn delete_selection(&mut self) -> bool {
        let (a, b) = self.selection();
        if a == b {
            return false;
        }
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.value.replace_range(ba..bb, "");
        self.caret = a;
        self.anchor = a;
        true
    }

    /// Typing or pasting: replaces the selection, up to the `maxlength`;
    /// line breaks become nothing, as a one-line input strips them.
    pub fn insert(&mut self, text: &str, now: f64) {
        self.delete_selection();
        let room = INPUT_MAX_LENGTH.saturating_sub(self.len());
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(room)
            .collect();
        let at = self.byte(self.caret);
        self.value.insert_str(at, &text);
        let n = text.chars().count();
        self.set_caret(self.caret + n, false, now);
    }

    /// The start of the word before `index` (Ctrl with an arrow or delete).
    fn word_start(&self, index: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let mut i = index.min(chars.len());
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    /// The end of the word after `index`.
    fn word_end(&self, index: usize) -> usize {
        let chars: Vec<char> = self.value.chars().collect();
        let mut i = index.min(chars.len());
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        i
    }

    /// The editing keys; whether the key was one.
    pub fn key(&mut self, key: Key, ctrl: bool, shift: bool, now: f64) -> bool {
        let len = self.len();
        match key {
            Key::Code(8) => {
                if !self.delete_selection() && self.caret > 0 {
                    let from = if ctrl {
                        self.word_start(self.caret)
                    } else {
                        self.caret - 1
                    };
                    self.anchor = from;
                    self.delete_selection();
                }
                self.moved_at = now;
            }
            Key::Delete => {
                if !self.delete_selection() && self.caret < len {
                    let to = if ctrl {
                        self.word_end(self.caret)
                    } else {
                        self.caret + 1
                    };
                    self.anchor = to;
                    self.delete_selection();
                }
                self.moved_at = now;
            }
            Key::ArrowLeft => {
                let (a, b) = self.selection();
                let to = if ctrl {
                    self.word_start(self.caret)
                } else if a != b && !shift {
                    a
                } else {
                    self.caret.saturating_sub(1)
                };
                self.set_caret(to, shift, now);
            }
            Key::ArrowRight => {
                let (a, b) = self.selection();
                let to = if ctrl {
                    self.word_end(self.caret)
                } else if a != b && !shift {
                    b
                } else {
                    self.caret + 1
                };
                self.set_caret(to, shift, now);
            }
            Key::Code(36) | Key::ArrowUp => self.set_caret(0, shift, now),
            Key::Code(35) | Key::ArrowDown => self.set_caret(len, shift, now),
            Key::Char('A') if ctrl => {
                self.anchor = 0;
                self.set_caret(len, true, now);
            }
            _ => return false,
        }
        true
    }

    /// How far the text is scrolled left so the caret shows in a box
    /// `width` wide (the box scrolls only as far as the caret needs).
    fn scroll(&self, canvas: &Canvas, size: f32, width: f32) -> f32 {
        let prefix = &self.value[..self.byte(self.caret)];
        (canvas.measure(S, prefix, size, false) - width).max(0.0)
    }

    /// The caret index nearest `x` from the start of the text.
    fn index_at(&self, canvas: &Canvas, size: f32, x: f32) -> usize {
        let mut best = (0, x.abs());
        let mut prefix = String::new();
        for (i, c) in self.value.chars().enumerate() {
            prefix.push(c);
            let w = canvas.measure(S, &prefix, size, false);
            if (w - x).abs() < best.1 {
                best = (i + 1, (w - x).abs());
            }
        }
        best.0
    }
}

/// A `FormElementInput` before the item chooser (the puzzle submit
/// dialog's name box).
#[derive(Debug, Clone, PartialEq)]
pub struct FormInput {
    pub label: String,
    pub input: TextInput,
    pub validator: Validator,
    pub placeholder: String,
}

/// `DialogWithForm`'s elements: maybe a labeled text box, an item chooser
/// (maybe labeled), then a text box (maybe labeled). The constant
/// signal's form is a chooser and a labeled text box; the puzzle submit
/// form has all of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    /// A text box before the chooser.
    pub before: Option<FormInput>,
    /// The chooser's `<label>` (rich text whose `<link>` opens `link`).
    pub items_label: String,
    /// `FormElementItemChooser.items`.
    pub items: Vec<Item>,
    /// A chosen item writes its short key into the last text box and the
    /// dialog stays (the submit form), instead of `valueChosen` closing it.
    pub choose_fills_input: bool,
    /// The text box's `<label>`: rich text whose `<link>` opens `link`.
    pub label: String,
    pub link: Option<&'static str>,
    pub input: TextInput,
    pub validator: Validator,
    pub placeholder: String,
}

impl Form {
    /// The text box is focused with its text selected (`focus()` of the
    /// last element, a frame after the dialog shows).
    pub fn new(
        items: Vec<Item>,
        label: &str,
        link: Option<&'static str>,
        default: &str,
        validator: Validator,
        now: f64,
    ) -> Form {
        let mut input = TextInput::new(default, now);
        input.focus_and_select(now);
        Form {
            before: None,
            items_label: String::new(),
            items,
            choose_fills_input: false,
            label: label.to_string(),
            link,
            input,
            validator,
            placeholder: String::new(),
        }
    }

    /// `hasAnyInvalid()` negated.
    pub fn is_valid(&self) -> bool {
        self.validator.accepts(&self.input.value)
            && self
                .before
                .as_ref()
                .is_none_or(|b| b.validator.accepts(&b.input.value))
    }

    /// The text box with the focus, if one has it.
    fn focused_input_mut(&mut self) -> Option<&mut TextInput> {
        if let Some(b) = &mut self.before
            && b.input.focused
        {
            return Some(&mut b.input);
        }
        let input = &mut self.input;
        input.focused.then_some(input)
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
    /// `DialogWithForm`: its elements, under the content.
    pub form: Option<Form>,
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
    /// The form's item boxes, label lines and top, text box and link
    /// parts.
    items: Vec<Rect>,
    label_top: f32,
    label_lines: Vec<Vec<crate::hud::RichFragment>>,
    input: Option<Rect>,
    /// The text box before the chooser: its label's top and lines, and
    /// its box.
    before: Option<(f32, Vec<Vec<RichFragment>>, Rect)>,
    items_label_top: f32,
    items_label_lines: Vec<Vec<RichFragment>>,
    links: Vec<Rect>,
}

/// What a click or key on a dialog came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub purpose: Purpose,
    pub button: &'static str,
    /// The option picked (`optionSelected`), for an option chooser.
    pub option: Option<usize>,
    /// A form's value: the item picked (`valueChosen`), or on `ok` the
    /// text box's text as its validator reads it.
    pub item: Option<Item>,
}

/// The dialog stack. Only the top one shows its box; every open dialog
/// keeps its dimmed background.
#[derive(Debug, Clone, Default)]
pub struct Dialogs {
    pub stack: Vec<Dialog>,
    /// The button (index) under a press on the top dialog.
    pressed: Option<Option<usize>>,
    /// Hover and press transitions, per dialog (its show time) and target.
    fx: crate::press::Fx<(u64, usize)>,
    /// The dark theme: dialogs.scss's `DarkThemeOverride` colors.
    pub dark: bool,
    /// A form's confirm was refused (invalid input): the error sound is
    /// due (`SOUNDS.uiError`). Upstream also adds an `errorShake` class
    /// that no stylesheet animates.
    pub error: bool,
    /// A form label's link was clicked: the page to open.
    pub open_url: Option<&'static str>,
    /// A drag selecting in the focused text box.
    selecting: bool,
    /// The text box's value when its form was confirmed (`getValue()`).
    pub answered_text: Option<String>,
    /// The first text box's, for a form with two.
    pub answered_before: Option<String>,
    /// `text-align: center` inherited from the state (the login's
    /// `.prefab_LoadingState`): the title and the text centered.
    pub centered: bool,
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
            form: None,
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
            form: None,
        });
        self.pressed = None;
    }

    /// `showInfo(title, text, buttons = ["ok:good"])`.
    pub fn show_info(&mut self, purpose: Purpose, title: &str, text: &str, now: f64) {
        self.show(purpose, Kind::Info, title, text, &["ok:good"], now);
        audio::play(Sound::DialogOk);
    }

    /// `showInfo(title, text, buttons)` with buttons of its own.
    pub fn show_info_with(
        &mut self,
        purpose: Purpose,
        title: &str,
        text: &str,
        buttons: &[&'static str],
        now: f64,
    ) {
        self.show(purpose, Kind::Info, title, text, buttons, now);
        audio::play(Sound::DialogOk);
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
        audio::play(Sound::DialogError);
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

    /// `DialogWithForm`: `desc` and a `<br>`, then the form. Enter presses
    /// the confirm button (`ok`).
    #[allow(clippy::too_many_arguments)]
    pub fn show_form(
        &mut self,
        purpose: Purpose,
        title: &str,
        desc: &str,
        form: Form,
        buttons: &[&'static str],
        close_button: bool,
        now: f64,
    ) {
        self.show(purpose, Kind::Info, title, desc, buttons, now);
        if let Some(d) = self.stack.last_mut() {
            d.form = Some(form);
            d.close_button = close_button;
            // `DialogWithForm`: `enterHandler = confirmButtonId` ("ok").
            for b in &mut d.buttons {
                if b.id == "ok" {
                    b.enter_handler = true;
                }
            }
        }
    }

    /// `showLoadingDialog(text)`: shown until [`Dialogs::close_loading`].
    /// Escape and clicks do nothing to it.
    pub fn show_loading(&mut self, text: &str, now: f64) {
        self.show(Purpose::Info, Kind::Loading, "", text, &[], now);
    }

    /// The function `showLoadingDialog` returns: closes the newest loading
    /// dialog.
    pub fn close_loading(&mut self) {
        if let Some(i) = self.stack.iter().rposition(|d| d.kind == Kind::Loading) {
            self.stack.remove(i);
            self.pressed = None;
        }
    }

    /// The top dialog's form text box, while it has the focus.
    pub fn focused_input(&mut self) -> Option<&mut TextInput> {
        self.stack.last_mut()?.form.as_mut()?.focused_input_mut()
    }

    /// Text typed into the focused text box; whether there was one.
    pub fn text_input(&mut self, text: &str, now: f64) -> bool {
        match self.focused_input() {
            Some(input) => {
                input.insert(text, now);
                true
            }
            None => false,
        }
    }

    /// An editing key (repeats included) for the focused text box;
    /// whether it took it.
    pub fn input_key(&mut self, key: Key, ctrl: bool, shift: bool, now: f64) -> bool {
        self.focused_input()
            .is_some_and(|input| input.key(key, ctrl, shift, now))
    }

    /// A focused form text box's keys, with the clipboard (Ctrl+C, X, V,
    /// the browser's own); whether the key was one. `clipboard` is opened
    /// on first use and kept, so what we copied stays there.
    pub fn edit_key(
        &mut self,
        key: Key,
        ctrl: bool,
        shift: bool,
        clipboard: &mut Option<crate::clipboard::Clipboard>,
        now: f64,
    ) -> bool {
        if ctrl && matches!(key, Key::Char('C' | 'X' | 'V')) {
            let Some(input) = self.focused_input() else {
                return false;
            };
            if clipboard.is_none() {
                *clipboard = crate::clipboard::Clipboard::new().ok();
            }
            if key == Key::Char('V') {
                let text = clipboard.as_mut().and_then(|c| c.get_text().ok());
                if let Some(text) = text {
                    input.insert(&text, now);
                }
            } else {
                let selected = input.selected_text().to_string();
                if !selected.is_empty() {
                    if let Some(clipboard) = clipboard {
                        let _ = clipboard.set_text(selected);
                    }
                    if key == Key::Char('X') {
                        input.insert("", now);
                    }
                }
            }
            return true;
        }
        self.input_key(key, ctrl, shift, now)
    }

    /// `closeDialog`: closes the top dialog with no answer.
    pub fn close_top(&mut self) {
        self.stack.pop();
        self.pressed = None;
    }

    /// `internalButtonHandler`: closes the top dialog with `button`.
    /// A form's `ok` (`confirmButtonId`) with an invalid element plays the
    /// error sound and leaves the dialog open.
    fn answer(&mut self, index: usize) -> Option<Answer> {
        let dialog = self.stack.last()?;
        let button = dialog.buttons[index].id;
        let mut item = None;
        if let Some(form) = &dialog.form
            && button == "ok"
        {
            if !form.is_valid() {
                self.error = true;
                audio::play(Sound::UiError);
                return None;
            }
            item = form.validator.parse(&form.input.value);
            self.answered_text = Some(form.input.value.clone());
            self.answered_before = form.before.as_ref().map(|b| b.input.value.clone());
        }
        let dialog = self.stack.pop()?;
        self.pressed = None;
        self.selecting = false;
        Some(Answer {
            purpose: dialog.purpose,
            button,
            option: None,
            item,
        })
    }

    /// What a press on the top dialog is over: a button, an option (after
    /// the buttons) or the close button (after both).
    fn target_index(dialog: &Dialog, layout: &Layout, pos: [f32; 2], now: f64) -> Option<usize> {
        let n = dialog.buttons.len();
        if let Some(i) = layout
            .buttons
            .iter()
            .enumerate()
            .position(|(i, b)| b.contains(pos[0], pos[1]) && !Self::locked(dialog, i, now))
        {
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
        if layout.close.is_some_and(|c| c.contains(pos[0], pos[1])) {
            return Some(n + layout.options.len());
        }
        let first_item = n + layout.options.len() + 1;
        if let Some(i) = layout.items.iter().position(|r| r.contains(pos[0], pos[1])) {
            return Some(first_item + i);
        }
        layout
            .links
            .iter()
            .any(|r| r.contains(pos[0], pos[1]))
            .then_some(first_item + layout.items.len())
    }

    /// Acts on a target from `target_index`.
    fn press(&mut self, index: usize) -> Option<Answer> {
        let dialog = self.stack.last()?;
        let n = dialog.buttons.len();
        if index < n {
            return self.answer(index);
        }
        let first_item = n + dialog.options.len() + 1;
        let items = dialog.form.as_ref().map_or(0, |f| f.items.len());
        if index >= first_item + items {
            // A link in the form's label: the page opens, the dialog stays.
            self.open_url = dialog.form.as_ref().and_then(|f| f.link);
            return None;
        }
        if index >= first_item && dialog.form.as_ref().is_some_and(|f| f.choose_fills_input) {
            // The submit form: `shapeKeyInput.setValue(definition.getHash())`
            // and the dialog stays.
            let form = self.stack.last_mut()?.form.as_mut()?;
            if let Item::Shape(shape) = form.items[index - first_item] {
                form.input.set_value(&shape.to_short_key());
            }
            return None;
        }
        let dialog = self.stack.pop()?;
        self.pressed = None;
        self.selecting = false;
        if index < n + dialog.options.len() {
            // The options' detectors are silent; the click plays it.
            audio::play(Sound::UiClick);
            return Some(Answer {
                purpose: dialog.purpose,
                button: "optionSelected",
                option: Some(index - n),
                item: None,
            });
        }
        if index >= first_item {
            // `valueChosen`: the dialog closes with the item.
            let item = dialog.form.as_ref().map(|f| f.items[index - first_item]);
            return Some(Answer {
                purpose: dialog.purpose,
                button: "valueChosen",
                option: None,
                item,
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
        // The `keydown` handlers (Enter and Escape buttons) come first.
        let index = dialog.buttons.iter().position(|b| match key {
            Key::Enter => b.enter || b.enter_handler,
            Key::Escape => b.escape,
            _ => false,
        });
        if let Some(index) = index {
            return self.answer(index);
        }
        // Then `backButton`, which on a dialog with a close button closes it.
        if key == Key::Escape && dialog.close_button {
            self.stack.pop();
            self.pressed = None;
        }
        None
    }

    fn layout(canvas: &Canvas, ui: &Ui, dialog: &Dialog) -> Layout {
        let r = |v: f32| ui.r(v);
        let pad = r(1.2);
        let content_w = r(35.0);
        let lines = rich_text(canvas, ui, &dialog.content, content_w);
        // `.optionParent`: two columns 0.5rem apart, each option `padding:
        // 1rem` around a line of `PlainText`.
        let rows = dialog.options.len().div_ceil(2);
        let option_h = r(2.0) + r(1.7);
        // A form: the item chooser (`margin: 1rem 0`, ten columns 0.3rem
        // apart, rows 0.5rem apart, 2.5rem items centered in their cells),
        // the label's lines, then the text box (`margin: 1rem 0`, `padding:
        // 1.1rem 1.2rem` around a 2.1rem line). The content scrolls, so the
        // last margin counts.
        let text_h = line_tops(ui, &lines).1;
        // A form without items has no chooser, one with a `null` label no
        // `<label>` (the marker's). Each element's 1rem margins collapse
        // with the one before unless a label stands between.
        struct FormTops {
            before: Option<(f32, Vec<Vec<RichFragment>>, f32)>,
            items_label: (f32, Vec<Vec<RichFragment>>),
            chooser_top: f32,
            label: (f32, Vec<Vec<RichFragment>>),
            input_top: f32,
            bottom: f32,
        }
        let form = dialog.form.as_ref().map(|form| {
            let (mut y, mut pending) = (text_h, 0.0f32);
            let mut place = |label_h: f32, el_h: f32| {
                let label_top = y + pending;
                if label_h > 0.0 {
                    y = label_top + label_h;
                    pending = 0.0;
                }
                let el_top = y + pending.max(r(1.0));
                y = el_top + el_h;
                pending = r(1.0);
                (label_top, el_top)
            };
            let before = form.before.as_ref().map(|b| {
                let lines = rich_text(canvas, ui, &b.label, content_w);
                let (label_top, input_top) = place(line_tops(ui, &lines).1, r(4.3));
                (label_top, lines, input_top)
            });
            let rows = form.items.len().div_ceil(10);
            let items_lines = rich_text(canvas, ui, &form.items_label, content_w);
            let (items_label_top, chooser_top) = if rows == 0 {
                (0.0, 0.0)
            } else {
                let chooser_h = rows as f32 * r(2.5) + rows.saturating_sub(1) as f32 * r(0.5);
                place(line_tops(ui, &items_lines).1, chooser_h)
            };
            // `label: null` (or ""): no `<label>` at all.
            let label_lines = if form.label.is_empty() {
                Vec::new()
            } else {
                rich_text(canvas, ui, &form.label, content_w)
            };
            let (label_top, input_top) = place(line_tops(ui, &label_lines).1, r(4.3));
            FormTops {
                before,
                items_label: (items_label_top, items_lines),
                chooser_top,
                label: (label_top, label_lines),
                input_top,
                bottom: y + pending,
            }
        });
        let content_h = if let Some(tops) = &form {
            tops.bottom
        } else if dialog.options.is_empty() {
            text_h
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
        let x0 = inner.x + pad;
        let mut items = Vec::new();
        let mut label_top = content_top;
        let mut label_lines = Vec::new();
        let mut input = None;
        let mut before = None;
        let mut items_label_top = content_top;
        let mut items_label_lines = Vec::new();
        let mut links = Vec::new();
        let mut add_links = |lines: &[Vec<RichFragment>], top0: f32| {
            let tops = line_tops(ui, lines).0;
            for (line, top) in lines.iter().zip(&tops) {
                for frag in line.iter().filter(|f| f.link) {
                    links.push(Rect::new(
                        x0 + frag.x,
                        top0 + top,
                        canvas.measure(S, &frag.text, r(1.3), false),
                        r(1.7),
                    ));
                }
            }
        };
        // Links in the text (`fillInLinkIntoTranslation`), then the labels'.
        add_links(&lines, content_top);
        if let (Some(f), Some(tops)) = (&dialog.form, form) {
            if let Some((top, lines, input_top)) = tops.before {
                add_links(&lines, content_top + top);
                before = Some((
                    content_top + top,
                    lines,
                    Rect::new(x0, content_top + input_top, content_w, r(4.3)),
                ));
            }
            let gap = r(0.3);
            let cell_w = (content_w - 9.0 * gap) / 10.0;
            items = (0..f.items.len())
                .map(|i| {
                    let cx = x0 + (i % 10) as f32 * (cell_w + gap) + cell_w / 2.0;
                    let y = content_top + tops.chooser_top + (i / 10) as f32 * (r(2.5) + r(0.5));
                    Rect::new(cx - r(2.5) / 2.0, y, r(2.5), r(2.5))
                })
                .collect();
            items_label_top = content_top + tops.items_label.0;
            add_links(&tops.items_label.1, items_label_top);
            items_label_lines = tops.items_label.1;
            label_top = content_top + tops.label.0;
            add_links(&tops.label.1, label_top);
            label_lines = tops.label.1;
            input = Some(Rect::new(
                x0,
                content_top + tops.input_top,
                content_w,
                r(4.3),
            ));
        }
        Layout {
            inner,
            title_top,
            content_top,
            lines,
            buttons,
            options,
            close,
            items,
            label_top,
            label_lines,
            input,
            before,
            items_label_top,
            items_label_lines,
            links,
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
        let ui = Ui::new(canvas.camera.viewport);
        let layout = Self::layout(canvas, &ui, dialog);
        let target = Self::target_index(dialog, &layout, pos, now);
        self.pressed = Some(target);
        // The buttons', the close button's and the items' click detectors
        // play the click on touchdown (not the options' nor the links').
        let n = dialog.buttons.len();
        let first_item = n + dialog.options.len() + 1;
        if let Some(i) = target
            && (i < n || i + 1 >= first_item)
            && i < first_item + layout.items.len()
        {
            audio::play(Sound::UiClick);
        }
        // The focus follows the press: the text box takes it, with the
        // caret at the press; anything else in the dialog takes it away.
        if let Some(form) = self.stack.last_mut().and_then(|d| d.form.as_mut()) {
            let before_rect = layout.before.as_ref().map(|b| b.2);
            form.input.focused = false;
            if let Some(b) = &mut form.before {
                b.input.focused = false;
            }
            let hit = match (layout.input, before_rect, &mut form.before) {
                (Some(rect), _, _) if rect.contains(pos[0], pos[1]) => {
                    Some((&mut form.input, rect))
                }
                (_, Some(rect), Some(b)) if rect.contains(pos[0], pos[1]) => {
                    Some((&mut b.input, rect))
                }
                _ => None,
            };
            if let Some((input, rect)) = hit {
                let index = Self::input_index(canvas, &ui, input, rect, pos[0]);
                input.focused = true;
                input.set_caret(index, false, now);
                self.selecting = true;
            }
        }
        true
    }

    /// The caret index under `x` in the text box `rect`.
    fn input_index(canvas: &Canvas, ui: &Ui, input: &TextInput, rect: Rect, x: f32) -> usize {
        let size = ui.r(1.6);
        let width = rect.w - 2.0 * ui.r(1.2);
        let scroll = input.scroll(canvas, size, width);
        input.index_at(canvas, size, x - rect.x - ui.r(1.2) + scroll)
    }

    /// A move: leaving a held button cancels its press (`mouseout`); a
    /// drag from the text box selects.
    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) {
        let Some(dialog) = self.stack.last() else {
            return;
        };
        if let Some(Some(held)) = self.pressed
            && Self::button_at(canvas, dialog, pos, now) != Some(held)
        {
            self.pressed = None;
        }
        if !self.selecting {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let layout = Self::layout(canvas, &ui, dialog);
        let Some(form) = self.stack.last_mut().and_then(|d| d.form.as_mut()) else {
            return;
        };
        let rect = if form.before.as_ref().is_some_and(|b| b.input.focused) {
            layout.before.map(|b| b.2)
        } else {
            layout.input
        };
        if let (Some(rect), Some(input)) = (rect, form.focused_input_mut()) {
            let index = Self::input_index(canvas, &ui, input, rect, pos[0]);
            input.set_caret(index, true, now);
        }
    }

    /// A release: a button pressed and released over it answers the
    /// dialog (`ClickDetector`).
    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2], now: f64) -> Option<Answer> {
        self.selecting = false;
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
            let (k, element, inner_fade) = entrance(t as f64);
            // Dark: rgba(lightness($darkModeGameBackground, -5%), 0.9).
            let modal = if self.dark {
                Rgba::from_rgba(72, 76, 88, 0.9)
            } else {
                MODAL_BG
            };
            let bg_alpha = modal.0[3] * k * element;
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
            if dialog.kind == Kind::Loading {
                // Not a `.dialogInner`: only the element's own fade.
                draw_loading(canvas, &ui, &dialog.content, t, element);
                continue;
            }
            let o = inner_fade * element;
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
        // Each target's hover and press, as its CSS transitions ease them.
        let fx = |index: usize, rect: &Rect, timing: crate::press::Timing| {
            let hovered = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
            let pressed = matches!(self.pressed, Some(Some(p)) if p == index);
            self.fx.get(
                &(dialog.shown_at.to_bits(), index),
                hovered,
                pressed,
                timing,
                now,
            )
        };
        let n_buttons = dialog.buttons.len();
        let close_index = n_buttons + layout.options.len();
        // box-shadow: 0 0.5rem 1.5rem rgba(0, 0, 0, 0.1)
        let (shadow, margin) =
            canvas
                .assets
                .box_shadow(inner.w, inner.h, r(0.6), 0.0, r(1.5), r(0.5));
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
        let inner_bg = if dark {
            Rgba::from_rgba(61, 64, 74, 1.0)
        } else {
            Rgba::WHITE
        };
        canvas.rounded_rect(S, inner, r(0.6), inner_bg.with_alpha(opacity));
        let x0 = inner.x + r(1.2);
        let text = BODY_TEXT.with_alpha(opacity);
        // The title (with the close button) is inverted in the dark theme.
        let title_start = canvas.list.len();
        let (title_x, title_align) = if self.centered {
            (inner.x + inner.w / 2.0, Align::Center)
        } else {
            (x0, Align::Left)
        };
        text_line(
            canvas,
            &dialog.title.to_uppercase(),
            title_x,
            layout.title_top,
            r(2.1),
            r(1.9),
            false,
            text,
            title_align,
        );
        if dark {
            canvas.list.invert_from(title_start);
        }
        // `.content`: #aaa in the dark theme.
        let content = if dark { Rgba::hex(0xaaaaaa) } else { BODY_TEXT };
        let text = content.with_alpha(opacity);
        let mut lines = layout.lines.clone();
        if self.centered {
            let content_w = inner.w - 2.0 * r(1.2);
            for line in &mut lines {
                let w = line
                    .last()
                    .map(|f| f.x + canvas.measure(S, &f.text, r(1.3), f.bold && DOM_BOLD))
                    .unwrap_or(0.0);
                let dx = ((content_w - w) / 2.0).max(0.0);
                for f in line.iter_mut() {
                    f.x += dx;
                }
            }
        }
        draw_rich_lines(canvas, ui, &lines, x0, layout.content_top, text, opacity);
        if let (Some(form), Some(input_rect)) = (&dialog.form, layout.input) {
            self.draw_form(
                canvas,
                ui,
                form,
                &layout,
                input_rect,
                mouse,
                now,
                opacity,
                text,
                (dialog.buttons.len(), dialog.shown_at),
            );
        }
        for (i, (label, rect)) in dialog.options.iter().zip(&layout.options).enumerate() {
            // `transition: background-color 0.12s`; `pressedOption` has no
            // style.
            let a = fx(n_buttons + i, rect, crate::press::Timing::STYLED);
            let active = dialog.active == Some(i);
            let (idle, hovered) = if dark {
                (
                    Rgba::from_rgba(72, 76, 88, 1.0),
                    Rgba::from_rgba(83, 88, 102, 1.0),
                )
            } else {
                (Rgba::hex(0xeeeeee), Rgba::hex(0xe7e7e7))
            };
            let (bg, fg) = if active {
                (BLUE, Rgba::WHITE)
            } else {
                (crate::press::mix(idle, hovered, a.hover), content)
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
            // `icons/close.png` at 80%, 0.7 opacity (0.4 on hover, over
            // 0.2 s); held, `pressedSmallElement`'s `scale(0.88)`.
            let fxa = fx(close_index, &close, crate::press::Timing::SLOW_HOVER);
            let a = fxa.hover_mix(0.7, 0.4);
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
            crate::press::scale_drawn(canvas, start, close, fxa.scale(0.88));
        }
        for (i, (b, rect)) in dialog.buttons.iter().zip(&layout.buttons).enumerate() {
            let locked = Self::locked(dialog, i, now);
            // A timed button takes no pointer events while locked.
            let a = if locked {
                fx(
                    i,
                    &Rect::new(0.0, 0.0, 0.0, 0.0),
                    crate::press::Timing::STYLED,
                )
            } else {
                fx(i, rect, crate::press::Timing::STYLED)
            };
            let o = opacity * a.hover_mix(1.0, 0.9);
            let start = canvas.list.len();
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
            // `.pressed { transform: scale(0.98) }`, at once.
            crate::press::scale_drawn(canvas, start, *rect, a.scale(0.98));
        }
    }

    /// A form's item chooser, label and text box.
    #[allow(clippy::too_many_arguments)]
    fn draw_form(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        form: &Form,
        layout: &Layout,
        rect: Rect,
        mouse: Option<[f32; 2]>,
        now: f64,
        opacity: f32,
        text: Rgba,
        (dialog_buttons, shown_at): (usize, f64),
    ) {
        let x0 = layout.inner.x + ui.r(1.2);
        if let (Some(b), Some((label_top, lines, b_rect))) = (&form.before, &layout.before) {
            draw_rich_lines(canvas, ui, lines, x0, *label_top, text, opacity);
            let valid = b.validator.accepts(&b.input.value);
            draw_input(
                canvas,
                ui,
                &b.input,
                valid,
                &b.placeholder,
                *b_rect,
                now,
                opacity,
            );
        }
        draw_rich_lines(
            canvas,
            ui,
            &layout.items_label_lines,
            x0,
            layout.items_label_top,
            text,
            opacity,
        );
        // `drawFullSizeOnCanvas` into a 128px canvas shown at 2.5rem:
        // everything fills its box (colors too); 0.9 opacity on hover.
        let first_item = dialog_buttons + layout.options.len() + 1;
        for (i, (item, b)) in form.items.iter().zip(&layout.items).enumerate() {
            // `canvas:hover { opacity: 0.9 }` with no transition; held, the
            // default `pressed` class's `scale(0.98)`.
            let hovered = mouse.is_some_and(|m| b.contains(m[0], m[1]));
            let pressed = matches!(self.pressed, Some(Some(p)) if p == first_item + i);
            let fx = self.fx.get(
                &(shown_at.to_bits(), first_item + i),
                hovered,
                pressed,
                crate::press::Timing::INSTANT,
                now,
            );
            let a = opacity * fx.hover_mix(1.0, 0.9);
            let start = canvas.list.len();
            let (cx, cy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
            match item {
                Item::Color(color) => {
                    let key = format!("colors/{}", color.name());
                    canvas.named_centered(S, &key, cx, cy, b.w, a);
                }
                _ => canvas.item(S, item, cx, cy, b.w, a),
            }
            crate::press::scale_drawn(canvas, start, *b, fx.scale(0.98));
        }
        // The `<label>`.
        draw_rich_lines(
            canvas,
            ui,
            &layout.label_lines,
            x0,
            layout.label_top,
            text,
            opacity,
        );
        let valid = form.validator.accepts(&form.input.value);
        draw_input(
            canvas,
            ui,
            &form.input,
            valid,
            &form.placeholder,
            rect,
            now,
            opacity,
        );
    }

    /// The rectangle of the top dialog's `index`th button (for tests and
    /// tools).
    pub fn button_rect(&self, canvas: &Canvas, index: usize) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog)
            .buttons
            .get(index)
            .copied()
    }

    /// The box of the top dialog's `index`th option.
    pub fn option_rect(&self, canvas: &Canvas, index: usize) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog)
            .options
            .get(index)
            .copied()
    }

    /// The top dialog's close button.
    pub fn close_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).close
    }

    /// The box of the top dialog's form item `index`.
    pub fn item_rect(&self, canvas: &Canvas, index: usize) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).items.get(index).copied()
    }

    /// The top dialog's form text box.
    pub fn input_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).input
    }

    /// The top dialog's form text box before its chooser.
    pub fn before_input_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).before.map(|b| b.2)
    }

    /// The top dialog's form label link.
    pub fn link_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Self::layout(canvas, &ui, dialog).links.first().copied()
    }

    /// The top dialog's box.
    pub fn inner_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let dialog = self.stack.last()?;
        let ui = Ui::new(canvas.camera.viewport);
        Some(Self::layout(canvas, &ui, dialog).inner)
    }
}

/// A form's text box: red while its value is invalid (`errored`), its
/// placeholder while empty, the selection and the blinking caret while
/// focused.
#[allow(clippy::too_many_arguments)]
fn draw_input(
    canvas: &mut Canvas,
    ui: &Ui,
    input: &TextInput,
    valid: bool,
    placeholder: &str,
    rect: Rect,
    now: f64,
    opacity: f32,
) {
    let r = |v: f32| ui.r(v);
    // The text box: red while its value is invalid (`errored`).
    let bg = if valid { INPUT_BG } else { INPUT_ERRORED };
    canvas.rounded_rect(S, rect, r(0.6), bg.with_alpha(opacity));
    let size = r(1.6);
    let left = rect.x + r(1.2);
    let top = rect.y + r(1.1);
    let width = rect.w - 2.0 * r(1.2);
    let scroll = input.scroll(canvas, size, width);
    // Each caret position's x, scrolled.
    let mut xs = vec![-scroll];
    let mut prefix = String::new();
    for c in input.value.chars() {
        prefix.push(c);
        xs.push(canvas.measure(S, &prefix, size, false) - scroll);
    }
    let (asc, desc) = canvas.assets.font.dom_line_metrics(size);
    let glyph_top = canvas.assets.font.dom_baseline(top, r(2.1), size) - asc;
    let (a, b) = input.selection();
    if input.focused && a != b {
        let xa = xs[a].clamp(0.0, width);
        let xb = xs[b].clamp(0.0, width);
        canvas.fill(
            S,
            Rect::new(left + xa, glyph_top, xb - xa, asc + desc),
            SELECTION.with_alpha(opacity),
        );
    }
    // The characters inside the box (the box clips the rest).
    if input.value.is_empty() && !placeholder.is_empty() {
        // `::placeholder`: #fff at 0.4 (common.scss), 0.8 when errored.
        let a = if valid { 0.4 } else { 0.8 };
        text_line(
            canvas,
            placeholder,
            left,
            top,
            r(2.1),
            size,
            false,
            Rgba::WHITE.with_alpha(a * opacity),
            Align::Left,
        );
    }
    let first = xs.iter().position(|x| *x >= -0.01).unwrap_or(0);
    let last = xs.iter().rposition(|x| *x <= width + 0.01).unwrap_or(0);
    if last > first {
        let visible: String = input.value.chars().skip(first).take(last - first).collect();
        text_line(
            canvas,
            &visible,
            left + xs[first],
            top,
            r(2.1),
            size,
            false,
            INPUT_TEXT.with_alpha(opacity),
            Align::Left,
        );
    }
    let blink = ((now - input.moved_at) / CARET_BLINK_SECONDS) as i64;
    if input.focused && a == b && blink % 2 == 0 {
        canvas.fill(
            S,
            Rect::new(left + xs[input.caret], glyph_top, 1.0, asc + desc),
            INPUT_TEXT.with_alpha(opacity),
        );
    }
}

/// `.content` text: 1.3rem `PlainText`, with `kbd` and `.keybinding`
/// boxes of the same text (`padding: 0.15rem 0.3rem 0.2rem`).
fn rich_text(canvas: &Canvas, ui: &Ui, markup: &str, max_w: f32) -> Vec<Vec<RichFragment>> {
    layout_rich_text_kbd(canvas, markup, ui.r(1.3), max_w, ui.r(1.3), ui.r(0.3))
}

/// A line with a key box is the box's 2.05rem and its 1px margins tall
/// (it sits on the text's baseline); any other line is 1.7rem. The lines'
/// tops and the total.
fn line_tops(ui: &Ui, lines: &[Vec<RichFragment>]) -> (Vec<f32>, f32) {
    let mut top = 0.0;
    let tops = lines
        .iter()
        .map(|line| {
            let at = top;
            top += if line.iter().any(|f| f.kbd) {
                ui.r(2.05) + 2.0
            } else {
                ui.r(1.7)
            };
            at
        })
        .collect();
    (tops, top)
}

/// Lines of rich text at 1.3rem on 1.7rem lines; a link is an `<a>`
/// (`$colorBlueBright`, the user agent's underline), a key a #eee box.
fn draw_rich_lines(
    canvas: &mut Canvas,
    ui: &Ui,
    lines: &[Vec<RichFragment>],
    x0: f32,
    top0: f32,
    text: Rgba,
    opacity: f32,
) {
    let r = |v: f32| ui.r(v);
    let link = BLUE.with_alpha(opacity);
    let (tops, _) = line_tops(ui, lines);
    for (line, line_top) in lines.iter().zip(tops) {
        let has_kbd = line.iter().any(|f| f.kbd);
        // The text's line box: below the key box's margin and top padding.
        let top = top0 + line_top + if has_kbd { 1.0 + r(0.15) } else { 0.0 };
        for frag in line {
            if frag.kbd {
                let label = frag.text.to_uppercase();
                let w = (canvas.measure(S, &label, r(1.3), false) + r(0.6)).max(r(1.2));
                let b = Rect::new(x0 + frag.x, top0 + line_top + 1.0, w, r(2.05));
                canvas.rounded_rect(S, b, r(0.3), Rgba::hex(0xeeeeee).with_alpha(opacity));
                text_line(
                    canvas,
                    &label,
                    b.x + w / 2.0,
                    top,
                    r(1.7),
                    r(1.3),
                    false,
                    KBD_TEXT.with_alpha(opacity),
                    Align::Center,
                );
                continue;
            }
            let color = if frag.link { link } else { text };
            text_line(
                canvas,
                &frag.text,
                x0 + frag.x,
                top,
                r(1.7),
                r(1.3),
                DOM_BOLD && frag.bold,
                color,
                Align::Left,
            );
            if frag.link {
                let baseline = canvas.assets.font.dom_baseline(top, r(1.7), r(1.3));
                let w = canvas.measure(S, &frag.text, r(1.3), false);
                let thickness = (r(1.3) / 15.0).max(1.0);
                canvas.fill(
                    S,
                    Rect::new(x0 + frag.x, baseline + r(1.3) * 0.1, w, thickness),
                    link,
                );
            }
        }
    }
}

/// One wedge of `res/ui/loading.svg`: a quarter of a circle, the SVG's
/// `scale(0.8)` about its middle applied, drawn white to be tinted.
const LOADING_WEDGE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path fill="#fff" d="M50 50L50 10A40 40 0 0 1 90 50Z"/></svg>"##;

/// `loading.svg`'s wedges: fill, `rotate` before the turning one, and the
/// turning one's period in seconds (its `animateTransform` from 0 to 360,
/// started when the page loaded; restarting it per dialog is close enough).
const LOADING_PARTS: [(Rgba, f32, f64); 4] = [
    (
        Rgba::from_rgba(29, 63, 114, 0.8),
        0.0,
        1.315_789_473_684_210_6,
    ),
    (
        Rgba::from_rgba(86, 153, 210, 0.8),
        90.0,
        1.754_385_964_912_280_6,
    ),
    (
        Rgba::from_rgba(216, 235, 249, 0.8),
        180.0,
        2.631_578_947_368_421_2,
    ),
    (
        Rgba::from_rgba(113, 194, 204, 0.8),
        270.0,
        5.263_157_894_736_842_5,
    ),
];

/// `.ingameDialog.loadingDialog`: a column in the middle of the screen,
/// the uppercase text (`margin-bottom: 1rem`, white) over
/// `.prefab_LoadingTextWithAnim`, whose `::after` is the 3.5rem spinner
/// and which itself grows to 1.2 and turns 160 degrees and back every
/// 1.5 s (`ease-in-out` each way).
fn draw_loading(canvas: &mut Canvas, ui: &Ui, text: &str, t: f32, alpha: f32) {
    let r = |v: f32| ui.r(v);
    let size = r(3.5);
    let text_h = if text.is_empty() {
        0.0
    } else {
        r(2.1) + r(1.0)
    };
    let top = (ui.h - text_h - size) / 2.0;
    if !text.is_empty() {
        text_line(
            canvas,
            &text.to_uppercase(),
            ui.w / 2.0,
            top,
            r(2.1),
            r(1.6),
            false,
            Rgba::WHITE.with_alpha(alpha),
            Align::Center,
        );
    }
    let rect = Rect::new((ui.w - size) / 2.0, top + text_h, size, size);
    draw_spinner(canvas, rect, t, alpha);
}

/// `loading.svg` in `rect`, `t` seconds into its animations, with the
/// `1.5s ease-in-out infinite` grow-and-turn (`50% { transform: scale(1.2)
/// rotate(160deg) }`) that both the loading dialog and the login's
/// `.loadingImage` put on it.
pub(crate) fn draw_spinner(canvas: &mut Canvas, rect: Rect, t: f32, alpha: f32) {
    let size = rect.w;
    let px = (size * canvas.dpr).round().max(1.0) as u32;
    let wedge = canvas.assets.cached(&format!("loading_wedge@{px}"), || {
        Image::render_svg(LOADING_WEDGE.as_bytes(), "loading wedge", px, px)
            .expect("the wedge renders")
    });
    // `@keyframes { 50% { transform: scale(1.2) rotate(160deg) } }`.
    let phase = (t % 1.5) / 0.75;
    let half = if phase <= 1.0 { phase } else { 2.0 - phase };
    let eased = ease_in_out(half);
    let scale = 1.0 + 0.2 * eased;
    let turn = 160f32.to_radians() * eased;
    let scaled = Rect::new(
        rect.center().0 - rect.w * scale / 2.0,
        rect.center().1 - rect.h * scale / 2.0,
        rect.w * scale,
        rect.h * scale,
    );
    for (color, base, period) in LOADING_PARTS {
        let spin = (f64::from(t) / period).fract() as f32 * std::f32::consts::TAU;
        canvas.list.sprite_rotated(
            S,
            &wedge,
            scaled,
            scaled.center(),
            base.to_radians() + spin + turn,
            color.with_alpha(color.0[3] * alpha),
        );
    }
}

/// `.ingameDialog`'s entrance, `t` seconds after it shows: how much of
/// its background color has come in (the 0.12 s animation from
/// `transparent`), the element's opacity (from 0.5 in the same
/// animation), and `.dialogInner`'s opacity (its 0.2 s transition, which
/// starts when `DynamicDomAttach` adds `visible` 15 ms in).
pub(crate) fn entrance(t: f64) -> (f32, f32, f32) {
    let k = ease_in_out((t / 0.12) as f32);
    let inner = ease_in_out(((t - 0.015) / 0.2) as f32);
    (k, 0.5 + 0.5 * k, inner)
}

/// CSS `ease-in-out`: `cubic-bezier(0.42, 0, 0.58, 1)`.
pub(crate) fn ease_in_out(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // Solve the curve's x(u) = x by bisection, then take y(u).
    let bez = |u: f32, a: f32, b: f32| {
        3.0 * (1.0 - u) * (1.0 - u) * u * a + 3.0 * (1.0 - u) * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if bez(mid, 0.42, 0.58) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez((lo + hi) / 2.0, 0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_parse_upstreams_strings() {
        let b = Button::parse("cancel:good:escape");
        assert_eq!(
            (b.id, b.style, b.escape, b.enter),
            ("cancel", "good", true, false)
        );
        let b = Button::parse("ok:bad:enter/timeout");
        assert!(b.enter && b.timeout && !b.escape);
        assert_eq!(Button::parse("ok").style, "");
    }

    #[test]
    fn enter_and_escape_answer_the_top_dialog() {
        let mut d = Dialogs::default();
        d.show_warning(
            Purpose::MassDelete,
            "t",
            "x",
            &["cancel:good:escape", "ok:bad:enter"],
            0.0,
        );
        assert_eq!(d.key_down(Key::Space), None);
        assert!(d.is_open());
        assert_eq!(
            d.key_down(Key::Enter),
            Some(Answer {
                purpose: Purpose::MassDelete,
                button: "ok",
                option: None,
                item: None
            })
        );
        assert!(!d.is_open());
        d.show_info(Purpose::Info, "t", "x", 0.0);
        // An info dialog's OK has no key.
        assert_eq!(d.key_down(Key::Escape), None);
        assert_eq!(d.key_down(Key::Enter), None);
    }

    #[test]
    fn the_api_login_form_is_laid_out_as_upstream_lays_it_out() {
        // Boxes from upstream's own login state at 1280x720.
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        let mut d = Dialogs::default();
        let form = Form::new(Vec::new(), "", None, "", Validator::NonEmpty, 0.0);
        d.show_form(
            Purpose::ApiLogin,
            "API Login",
            "Enter the Puzzle DLC API token:",
            form,
            &["cancel", "ok:good"],
            false,
            0.0,
        );
        let input = d.input_rect(&canvas).unwrap();
        let ok = d.button_rect(&canvas, 1).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        assert!(near(input.y, 331.97) && near(input.h, 58.81), "{input:?}");
        assert!(
            near(ok.x, 756.28) && near(ok.y, 424.97) && near(ok.w, 123.11),
            "{ok:?}"
        );
        // `enterHandler` presses OK without showing a keycap.
        assert!(!d.stack[0].buttons[1].enter);
    }

    #[test]
    fn the_puzzle_submit_form_takes_a_name_an_icon_and_its_key() {
        use shapez_sim::shape::Shape;
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        let shape = Shape::parse("CuCuCuCu").unwrap();
        let mut form = Form::new(
            vec![Item::Shape(shape); 8],
            "",
            Some("https://viewer.shapez.io"),
            "",
            Validator::ShortKey,
            0.0,
        );
        form.choose_fills_input = true;
        form.items_label = "pick an <link>icon</link>".into();
        form.before = Some(FormInput {
            label: "name".into(),
            input: TextInput::new("", 0.0),
            validator: Validator::PuzzleName,
            placeholder: "name".into(),
        });
        let mut d = Dialogs::default();
        d.show_form(
            Purpose::SubmitPuzzle,
            "t",
            "<br>",
            form,
            &["ok:good:enter"],
            true,
            0.0,
        );
        let name = d.before_input_rect(&canvas).unwrap();
        let item = d.item_rect(&canvas, 0).unwrap();
        let key = d.input_rect(&canvas).unwrap();
        assert!(name.y + name.h < item.y && item.y + item.h < key.y);
        assert!(
            d.link_rect(&canvas)
                .is_some_and(|l| l.y > name.y && l.y < item.y)
        );
        // An icon fills the key and the form stays.
        let c = [item.x + 1.0, item.y + 1.0];
        assert!(d.mouse_down(&canvas, c, 1.0));
        assert_eq!(d.mouse_up(&canvas, c, 1.0), None);
        assert!(d.is_open());
        assert_eq!(d.stack[0].form.as_ref().unwrap().input.value, "CuCuCuCu");
        // The name is still too short.
        assert_eq!(d.key_down(Key::Enter), None);
        assert!(d.is_open() && d.error);
        let c = [name.x + 5.0, name.y + 5.0];
        d.mouse_down(&canvas, c, 2.0);
        d.mouse_up(&canvas, c, 2.0);
        assert!(d.text_input(" my puzzle ", 2.0));
        assert_eq!(d.key_down(Key::Enter).map(|a| a.button), Some("ok"));
        assert_eq!(d.answered_before.as_deref(), Some(" my puzzle "));
        assert_eq!(d.answered_text.as_deref(), Some("CuCuCuCu"));
    }
}
