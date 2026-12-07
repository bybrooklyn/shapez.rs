//! The puzzle modes' HUD parts (`hud/parts/puzzle_*.js`, `next_puzzle.js`
//! and their stylesheets): the back button and the DLC logo in both modes;
//! the editor's title, instructions, zone settings and review button; the
//! player's title, puzzle info, clear and reset buttons, next-puzzle button
//! and the completion screen.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::format::format_big_number_full;
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::World;
use shapez_sim::puzzle::PuzzleMeta;

use crate::hud::{BODY_TEXT, GREEN, Hud, S, Ui, layout_rich_text, text_line};
use crate::press::Amounts;

/// `$colorBlueBright`, `.styledButton`'s background.
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
/// `$accentColorDark`.
const ACCENT_DARK: Rgba = Rgba::hex(0x7d808a);
/// `color.adjust($accentColorDark, $lightness: -25%)` and `+15%`.
const INFO_TEXT: Rgba = Rgba::from_rgba(64, 66, 71, 1.0);
const DARK_INFO_TEXT: Rgba = Rgba::from_rgba(165, 167, 174, 1.0);
/// `$ingameHudBg`.
const HUD_BG: Rgba = Rgba::from_rgba(0x33, 0x34, 0x3b, 0.9);
/// `$colorRedBright`: the heart once liked.
const RED: Rgba = Rgba::hex(0xef5072);
/// The review and next buttons' text (`color: #333438`).
const BUTTON_TEXT: Rgba = Rgba::hex(0x333438);
/// Chrome's default `<button>` padding: 1px top and bottom, 6px sides.
const UA_PAD_X: f32 = 6.0;
const UA_PAD_Y: f32 = 1.0;

/// What a click on the puzzle HUD asks the game to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PuzzleAction {
    /// `goBackToMenu()` (to the puzzle menu).
    BackToMenu,
    /// `modifyZone(dw, dh)`.
    ModifyZone(i32, i32),
    Trim,
    ClearItems,
    ResetPuzzle,
    /// `startReview()`.
    Review,
    Share,
    Report,
    /// The next-puzzle button (`HUDPuzzleNextPuzzle`).
    NextPuzzle,
    /// The completion screen closed: `trackCompleted(liked, time)`, then
    /// the puzzle menu, the next puzzle or back to the game.
    Completed {
        liked: bool,
        time: f64,
        then: AfterCompletion,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterCompletion {
    KeepPlaying,
    Menu,
    NextPuzzle,
}

/// A clickable part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Back,
    ZoneWidth(i32),
    ZoneHeight(i32),
    Trim,
    ClearItems,
    Reset,
    Review,
    Share,
    Report,
    Next,
    Like,
    Continue,
    Menu,
    CompleteNext,
    /// The completion screen's background: it takes every click.
    Blocker,
}

/// `HUDPuzzleCompleteNotification` while it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub shown_at: f64,
    pub liked: bool,
    /// When the heart was last turned on (its pop).
    liked_at: f64,
    /// `timeOfCompletion`: game time when the last goal was met.
    pub time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct PuzzleHud {
    /// The puzzle being played (`PuzzlePlayGameMode.puzzle.meta`); `None`
    /// in the editor.
    pub meta: Option<PuzzleMeta>,
    /// `nextPuzzles`: puzzle ids queued after this one.
    pub next_puzzles: Vec<i64>,
    pub completion: Option<Completion>,
    pub dark: bool,
    pressed: Option<Target>,
    /// The buttons' eased hovers and presses.
    fx: crate::press::Fx<Target>,
}

/// Where the parts are this frame.
#[derive(Debug, Clone, Default)]
struct Layout {
    targets: Vec<(Target, Rect)>,
    /// The settings panel's box (it takes clicks on its background too).
    panel: Option<Rect>,
    /// The zone's numbers: where they go.
    zone_values: [Option<Rect>; 2],
    zone_labels: [Option<Rect>; 2],
    zone_title: Option<Rect>,
}

impl Layout {
    fn rect(&self, target: Target) -> Option<Rect> {
        self.targets
            .iter()
            .find(|(t, _)| *t == target)
            .map(|(_, r)| *r)
    }
}

/// `formatSeconds(secs)`.
pub fn format_seconds(secs: f64) -> String {
    let secs = secs.ceil() as i64;
    if secs < 60 {
        t("global.time.secondsShort").replace("<seconds>", &secs.to_string())
    } else if secs < 3600 {
        t("global.time.minutesAndSecondsShort")
            .replace("<seconds>", &(secs % 60).to_string())
            .replace("<minutes>", &(secs / 60).to_string())
    } else {
        t("global.time.hoursAndMinutesShort")
            .replace("<minutes>", &((secs / 60) % 60).to_string())
            .replace("<hours>", &(secs / 3600).to_string())
    }
}

/// The editor's instructions (`T.ingame.puzzleEditorControls.instructions`).
fn instructions() -> Vec<String> {
    (0..)
        .map(|i| format!("ingame.puzzleEditorControls.instructions.{i}"))
        .take_while(|p| shapez_render::translations::has(p))
        .map(|p| t(&p))
        .collect()
}

impl PuzzleHud {
    pub fn new(meta: Option<PuzzleMeta>, next_puzzles: Vec<i64>) -> PuzzleHud {
        PuzzleHud {
            meta,
            next_puzzles,
            ..Default::default()
        }
    }

    /// `isBlockingOverlay()`.
    pub fn blocking(&self) -> bool {
        self.completion.is_some()
    }

    /// `show()` on `signals.puzzleComplete`.
    pub fn show_completion(&mut self, game_time: f64, now: f64) {
        crate::audio::play_ui(crate::audio::Sound::LevelComplete);
        self.completion = Some(Completion {
            shown_at: now,
            liked: false,
            liked_at: 0.0,
            time: game_time,
        });
    }

    fn styled_width(canvas: &Canvas, ui: &Ui, text: &str, size: f32) -> f32 {
        canvas.measure(S, &text.to_uppercase(), size, false) + ui.r(2.0)
    }

    /// The review and next buttons: `PlainText` uppercase with the arrow
    /// on the right (`padding-right: 2.5rem`), `top: 1.7rem; right: 1rem`
    /// with `padding: 0.3rem` around.
    fn corner_button(canvas: &Canvas, ui: &Ui, text: &str) -> Rect {
        let w = canvas.measure(S, &text.to_uppercase(), ui.r(1.3), false) + UA_PAD_X + ui.r(2.5);
        let h = ui.r(1.7) + 2.0 * UA_PAD_Y;
        Rect::new(
            ui.w - ui.r(1.0) - ui.r(0.3) - w,
            ui.r(1.7) + ui.r(0.3),
            w,
            h,
        )
    }

    fn layout(&self, canvas: &Canvas, world: &World) -> Layout {
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        let mut l = Layout::default();
        if let Some(c) = &self.completion {
            let d = Self::completion_layout(canvas, &ui, self, c);
            l.targets.push((Target::Like, d.like));
            l.targets.push((Target::Continue, d.buttons[0]));
            l.targets.push((Target::Menu, d.buttons[1]));
            if let Some(b) = d.buttons.get(2) {
                l.targets.push((Target::CompleteNext, *b));
            }
            l.targets
                .push((Target::Blocker, Rect::new(0.0, 0.0, ui.w, ui.h)));
            return l;
        }
        // `#ingame_HUD_PuzzleBackToMenu`: a 3rem button at `top: 1rem` with
        // `padding: 0.3rem`.
        l.targets
            .push((Target::Back, Rect::new(r(0.3), r(1.3), r(3.0), r(3.0))));
        let editor = world.mode.is_editor();
        if editor {
            l.targets.push((
                Target::Review,
                Self::corner_button(canvas, &ui, &t("puzzleMenu.reviewPuzzle")),
            ));
        } else if !self.next_puzzles.is_empty() {
            l.targets.push((
                Target::Next,
                Self::corner_button(canvas, &ui, &t("ingame.puzzleCompletion.nextPuzzle")),
            ));
        }
        if world.mode.is_editor() {
            self.editor_settings_layout(canvas, &ui, world, &mut l);
        } else {
            self.play_layout(canvas, &ui, &mut l);
        }
        l
    }

    /// `#ingame_HUD_PuzzleEditorSettings`: `bottom: 6rem; left: 1rem`,
    /// padding 1rem; the zone title, two plus-minus rows, then trim and
    /// clear items side by side and reset under them, full width.
    fn editor_settings_layout(&self, canvas: &Canvas, ui: &Ui, _world: &World, l: &mut Layout) {
        let r = |v: f32| ui.r(v);
        let small = r(1.0);
        let trim_w = Self::styled_width(
            canvas,
            ui,
            &t("ingame.puzzleEditorSettings.trimZone"),
            small,
        );
        let clear_w = Self::styled_width(
            canvas,
            ui,
            &t("ingame.puzzleEditorSettings.clearItems"),
            small,
        );
        let reset_w = Self::styled_width(
            canvas,
            ui,
            &t("ingame.puzzleEditorSettings.resetPuzzle"),
            small,
        );
        let bar_w = trim_w + r(0.4) + clear_w;
        let labels = [
            t("ingame.puzzleEditorSettings.zoneWidth"),
            t("ingame.puzzleEditorSettings.zoneHeight"),
        ];
        // `grid-template-columns: 1fr auto auto auto; grid-gap: 0.5rem`, the
        // label with `margin-right: 1rem`, buttons 1.5rem, the value at
        // least 1.5rem.
        let label_w = labels
            .iter()
            .map(|s| canvas.measure(S, s, small, false))
            .fold(0.0, f32::max);
        let value_w = canvas.measure(S, "20", small, false).max(r(1.5));
        let row_w = label_w + r(1.0) + 3.0 * r(0.5) + 2.0 * r(1.5) + value_w;
        let title_w = canvas.measure(
            S,
            &t("ingame.puzzleEditorSettings.zoneTitle").to_uppercase(),
            small,
            false,
        );
        let content_w = bar_w.max(row_w).max(reset_w).max(title_w);
        let button_h = r(1.3) + r(0.6);
        let row_h = r(1.5);
        let content_h = r(1.3) + 2.0 * (r(0.5) + row_h) + r(1.0) + button_h + r(0.4) + button_h;
        let panel = Rect::new(
            r(1.0),
            ui.h - r(6.0) - content_h - r(2.0),
            content_w + r(2.0),
            content_h + r(2.0),
        );
        l.panel = Some(panel);
        let x0 = panel.x + r(1.0);
        let mut y = panel.y + r(1.0);
        l.zone_title = Some(Rect::new(x0, y, title_w, r(1.3)));
        y += r(1.3);
        for (i, _) in labels.iter().enumerate() {
            y += r(0.5);
            let right = x0 + content_w;
            let plus = Rect::new(right - r(1.5), y, r(1.5), row_h);
            let value = Rect::new(plus.x - r(0.5) - value_w, y, value_w, row_h);
            let minus = Rect::new(value.x - r(0.5) - r(1.5), y, r(1.5), row_h);
            let (m, p) = if i == 0 {
                (Target::ZoneWidth(-1), Target::ZoneWidth(1))
            } else {
                (Target::ZoneHeight(-1), Target::ZoneHeight(1))
            };
            l.targets.push((m, minus));
            l.targets.push((p, plus));
            l.zone_values[i] = Some(value);
            l.zone_labels[i] = Some(Rect::new(x0, y, label_w, row_h));
            y += row_h;
        }
        y += r(1.0);
        l.targets
            .push((Target::Trim, Rect::new(x0, y, trim_w, button_h)));
        l.targets.push((
            Target::ClearItems,
            Rect::new(x0 + trim_w + r(0.4), y, clear_w, button_h),
        ));
        y += button_h + r(0.4);
        l.targets
            .push((Target::Reset, Rect::new(x0, y, content_w, button_h)));
    }

    /// The player's info column (`top: 7rem`) and settings panel
    /// (`bottom: 6rem`, two full-width buttons 0.5rem apart).
    fn play_layout(&self, canvas: &Canvas, ui: &Ui, l: &mut Layout) {
        let r = |v: f32| ui.r(v);
        if let Some(info) = Self::metadata_layout(canvas, ui, self.meta.as_ref()) {
            l.targets.push((Target::Share, info.share));
            l.targets.push((Target::Report, info.report));
        }
        let small = r(1.0);
        let clear_w = Self::styled_width(
            canvas,
            ui,
            &t("ingame.puzzleEditorSettings.clearItems"),
            small,
        );
        let reset_w = Self::styled_width(
            canvas,
            ui,
            &t("ingame.puzzleEditorSettings.resetPuzzle"),
            small,
        );
        let w = clear_w.max(reset_w);
        let button_h = r(1.3) + r(0.6);
        let content_h = 2.0 * button_h + r(0.5);
        let panel = Rect::new(
            r(1.0),
            ui.h - r(6.0) - content_h - r(2.0),
            w + r(2.0),
            content_h + r(2.0),
        );
        l.panel = Some(panel);
        let x0 = panel.x + r(1.0);
        let y0 = panel.y + r(1.0);
        l.targets
            .push((Target::ClearItems, Rect::new(x0, y0, w, button_h)));
        l.targets.push((
            Target::Reset,
            Rect::new(x0, y0 + button_h + r(0.5), w, button_h),
        ));
    }

    fn metadata_layout(canvas: &Canvas, ui: &Ui, meta: Option<&PuzzleMeta>) -> Option<Metadata> {
        let meta = meta?;
        let r = |v: f32| ui.r(v);
        let x0 = r(1.0);
        let mut y = r(7.0);
        // `.plays`: right-aligned in the 20rem column, then 1rem.
        let downloads = format_big_number_full(meta.downloads.max(0.0) as u64);
        let likes = format_big_number_full(meta.likes.max(0.0) as u64);
        let dw = canvas.measure(S, &downloads, r(1.0), false) + r(1.4);
        let lw = canvas.measure(S, &likes, r(1.0), false) + r(1.4);
        let plays_x = x0 + r(20.0) - (dw + r(1.0) + lw);
        let plays_y = y;
        y += r(1.3) + r(1.0);
        let rate = if meta.downloads > 0.0 {
            format!(
                "{}%",
                shapez_render::format::js_to_fixed(meta.completions / meta.downloads * 100.0, 1)
            )
        } else {
            "-".into()
        };
        let rows = vec![
            (t("ingame.puzzleMetadata.author"), meta.author.clone()),
            (t("ingame.puzzleMetadata.shortKey"), meta.short_key.clone()),
            (
                t("ingame.puzzleMetadata.averageDuration"),
                meta.average_time
                    .filter(|&s| s != 0.0)
                    .map_or("-".into(), format_seconds),
            ),
            (t("ingame.puzzleMetadata.completionRate"), rate),
        ];
        let mut info = Vec::new();
        for row in rows {
            info.push((y, row));
            y += r(0.9) + r(1.3) + r(0.5);
        }
        // `.buttons`: share (1rem text, at least 5rem) and report (0.8rem
        // text), each with `margin-bottom: 0.4rem`.
        let share_w =
            Self::styled_width(canvas, ui, &t("ingame.puzzleEditorSettings.share"), r(1.0))
                .max(r(5.0));
        let share = Rect::new(x0, y, share_w, r(1.3) + r(0.6));
        y += share.h + r(0.4);
        let report_w =
            Self::styled_width(canvas, ui, &t("ingame.puzzleEditorSettings.report"), r(0.8))
                .max(r(5.0));
        let report = Rect::new(x0, y, report_w, r(0.9) + r(0.6));
        Some(Metadata {
            plays: (plays_x, plays_y, downloads, likes, dw),
            info,
            share,
            report,
        })
    }

    /// Where a press lands.
    fn target_at(&self, canvas: &Canvas, world: &World, pos: [f32; 2]) -> Option<Target> {
        let l = self.layout(canvas, world);
        if let Some((t, _)) = l.targets.iter().find(|(_, r)| r.contains(pos[0], pos[1])) {
            return Some(*t);
        }
        None
    }

    /// Whether the point is over a part (the panel's background included),
    /// so the map doesn't get the press.
    pub fn covers(&self, canvas: &Canvas, world: &World, pos: [f32; 2]) -> bool {
        let l = self.layout(canvas, world);
        l.targets.iter().any(|(_, r)| r.contains(pos[0], pos[1]))
            || l.panel.is_some_and(|p| p.contains(pos[0], pos[1]))
    }

    /// CE's click detectors cancel a press when the pointer leaves the
    /// element: no click, even if it comes back before the release.
    pub fn mouse_move(&mut self, canvas: &Canvas, world: &World, pos: [f32; 2]) {
        if let Some(p) = self.pressed
            && self.target_at(canvas, world, pos) != Some(p)
        {
            self.pressed = None;
        }
    }

    pub fn mouse_down(&mut self, canvas: &Canvas, world: &World, pos: [f32; 2]) -> bool {
        let target = self.target_at(canvas, world, pos);
        self.pressed = target;
        if let Some(t) = target
            && t != Target::Blocker
        {
            crate::audio::play_ui(crate::audio::Sound::UiClick);
        }
        target.is_some() || self.covers(canvas, world, pos)
    }

    pub fn mouse_up(
        &mut self,
        canvas: &Canvas,
        world: &World,
        pos: [f32; 2],
        now: f64,
    ) -> Option<PuzzleAction> {
        let pressed = self.pressed.take()?;
        if self.target_at(canvas, world, pos) != Some(pressed) {
            return None;
        }
        let completed = |hud: &PuzzleHud, then| {
            let c = hud.completion.as_ref()?;
            Some(PuzzleAction::Completed {
                liked: c.liked,
                time: c.time.round(),
                then,
            })
        };
        match pressed {
            Target::Back => Some(PuzzleAction::BackToMenu),
            Target::ZoneWidth(d) => Some(PuzzleAction::ModifyZone(d, 0)),
            Target::ZoneHeight(d) => Some(PuzzleAction::ModifyZone(0, d)),
            Target::Trim => Some(PuzzleAction::Trim),
            Target::ClearItems => Some(PuzzleAction::ClearItems),
            Target::Reset => Some(PuzzleAction::ResetPuzzle),
            Target::Review => Some(PuzzleAction::Review),
            Target::Share => Some(PuzzleAction::Share),
            Target::Report => Some(PuzzleAction::Report),
            Target::Next => Some(PuzzleAction::NextPuzzle),
            Target::Like => {
                if let Some(c) = &mut self.completion {
                    c.liked = !c.liked;
                    c.liked_at = now;
                }
                None
            }
            Target::Continue => completed(self, AfterCompletion::KeepPlaying),
            Target::Menu => completed(self, AfterCompletion::Menu),
            Target::CompleteNext => completed(self, AfterCompletion::NextPuzzle),
            Target::Blocker => None,
        }
    }

    /// The box of a part, for tests and tools (`"back"`, `"review"`,
    /// `"zone-width+"`, `"trim"`, `"like"`, ...).
    pub fn rect_of(&self, canvas: &Canvas, world: &World, name: &str) -> Option<Rect> {
        let target = match name {
            "back" => Target::Back,
            "zone-width-" => Target::ZoneWidth(-1),
            "zone-width+" => Target::ZoneWidth(1),
            "zone-height-" => Target::ZoneHeight(-1),
            "zone-height+" => Target::ZoneHeight(1),
            "trim" => Target::Trim,
            "clear" => Target::ClearItems,
            "reset" => Target::Reset,
            "review" => Target::Review,
            "share" => Target::Share,
            "report" => Target::Report,
            "next" => Target::Next,
            "like" => Target::Like,
            "continue" => Target::Continue,
            "menu" => Target::Menu,
            "complete-next" => Target::CompleteNext,
            _ => return None,
        };
        self.layout(canvas, world).rect(target)
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        world: &World,
        mouse: Option<[f32; 2]>,
        ui_hidden: bool,
        now: f64,
    ) {
        let ui = Ui::new(canvas.camera.viewport);
        let l = self.layout(canvas, world);
        let hover =
            |t: Target| mouse.is_some_and(|m| l.rect(t).is_some_and(|r| r.contains(m[0], m[1])));
        // The back, review and next buttons ease `opacity` and `transform`
        // over 0.12s; the styled buttons ease only their `opacity` and
        // press at once.
        let fx = |t: Target| {
            use crate::press::Timing;
            let timing = match t {
                Target::Back | Target::Review | Target::Next => Timing::EASED,
                _ => Timing::STYLED,
            };
            self.fx
                .get(&t, hover(t), self.pressed == Some(t), timing, now)
        };
        if !ui_hidden {
            self.draw_parts(canvas, &ui, world, &l, &fx);
        }
        if let Some(c) = &self.completion {
            self.draw_completion(canvas, &ui, c, &fx, now);
        }
    }

    /// `.pressed { transform: scale(0.95) }`, eased.
    fn pressed_scale(canvas: &mut Canvas, start: usize, a: Amounts, rect: Rect) {
        crate::press::scale_drawn(canvas, start, rect, a.scale(0.95));
    }

    /// `.styledButton.pressed`: 98%, at once.
    fn styled_press(canvas: &mut Canvas, start: usize, a: Amounts, rect: Rect) {
        if a.press > 0.0 {
            crate::press::scale_drawn(canvas, start, rect, 0.98);
        }
    }

    fn draw_parts(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        l: &Layout,
        fx: &dyn Fn(Target) -> Amounts,
    ) {
        let r = |v: f32| ui.r(v);
        let dark = self.dark;
        let opacity = |t: Target| fx(t).hover_mix(1.0, 0.9);
        // Back button: `state_back_button.png` at 1.5rem, inverted in the
        // dark theme.
        if let Some(b) = l.rect(Target::Back) {
            let start = canvas.list.len();
            let (cx, cy) = b.center();
            let px = (r(1.5) * canvas.dpr).round() as u32;
            if let Some(region) = canvas
                .assets
                .ui_image("icons/state_back_button.png", px, px)
            {
                canvas.sprite(
                    S,
                    &region,
                    Rect::new(cx - r(0.75), cy - r(0.75), r(1.5), r(1.5)),
                    Rgba::WHITE.with_alpha(opacity(Target::Back)),
                );
            }
            if dark {
                canvas.list.invert_from(start);
            }
            Self::pressed_scale(canvas, start, fx(Target::Back), b);
        }
        // The DLC logo: 12rem x 4rem at (4rem, 0.7rem), `contain`.
        {
            let (bw, bh) = (r(12.0), r(4.0));
            let scale = (bw / 709.0).min(bh / 205.0);
            let (w, h) = (709.0 * scale, 205.0 * scale);
            let path = if dark {
                "puzzle_dlc_logo_inverse.png"
            } else {
                "puzzle_dlc_logo.png"
            };
            let (pw, ph) = (
                (w * canvas.dpr).round() as u32,
                (h * canvas.dpr).round() as u32,
            );
            if let Some(region) = canvas.assets.ui_image(path, pw, ph) {
                canvas.sprite(
                    S,
                    &region,
                    Rect::new(r(4.0) + (bw - w) / 2.0, r(0.7) + (bh - h) / 2.0, w, h),
                    Rgba::WHITE,
                );
            }
        }
        let heading = if dark { Rgba::hex(0xeeeeee) } else { BODY_TEXT };
        for (target, label) in [
            (Target::Review, t("puzzleMenu.reviewPuzzle")),
            (Target::Next, t("ingame.puzzleCompletion.nextPuzzle")),
        ] {
            let Some(b) = l.rect(target) else { continue };
            let start = canvas.list.len();
            let o = opacity(target);
            text_line(
                canvas,
                &label.to_uppercase(),
                b.x + UA_PAD_X,
                b.y + UA_PAD_Y,
                r(1.7),
                r(1.3),
                false,
                BUTTON_TEXT.with_alpha(o),
                Align::Left,
            );
            let px = (r(1.5) * canvas.dpr).round() as u32;
            if let Some(region) = canvas
                .assets
                .ui_image("icons/state_next_button.png", px, px)
            {
                canvas.sprite(
                    S,
                    &region,
                    Rect::new(
                        b.x + b.w - r(1.5),
                        b.y + (b.h - r(1.5)) / 2.0,
                        r(1.5),
                        r(1.5),
                    ),
                    Rgba::WHITE.with_alpha(o),
                );
            }
            if dark {
                canvas.list.invert_from(start);
            }
            Self::pressed_scale(canvas, start, fx(target), b);
        }
        if world.mode.is_editor() {
            // `#ingame_HUD_PuzzleEditorTitle`: `Heading`, uppercase, centered
            // at `top: 1.8rem`.
            text_line(
                canvas,
                &t("ingame.puzzleEditorControls.title").to_uppercase(),
                ui.w / 2.0,
                r(1.8),
                r(2.1),
                r(1.9),
                false,
                heading,
                Align::Center,
            );
            // `#ingame_HUD_PuzzleEditorControls`: 20rem wide at (1rem, 7rem),
            // `SuperDuperSmallText`, 1rem under each instruction.
            let start = canvas.list.len();
            let mut y = r(7.0);
            for text in instructions() {
                let lines = layout_rich_text(canvas, &text, r(0.8), r(20.0));
                for line in &lines {
                    for frag in line {
                        text_line(
                            canvas,
                            &frag.text,
                            r(1.0) + frag.x,
                            y,
                            r(0.9),
                            r(0.8),
                            frag.bold,
                            BODY_TEXT,
                            Align::Left,
                        );
                    }
                    y += r(0.9);
                }
                y += r(1.0);
            }
            if dark {
                canvas.list.invert_from(start);
            }
        } else if let Some(meta) = &self.meta {
            // `#ingame_HUD_PuzzlePlayTitle`: "PUZZLE" over the name.
            text_line(
                canvas,
                "PUZZLE",
                ui.w / 2.0,
                r(1.8),
                r(2.1),
                r(1.9),
                false,
                heading,
                Align::Center,
            );
            text_line(
                canvas,
                &meta.title.to_uppercase(),
                ui.w / 2.0,
                r(1.8) + r(2.1),
                r(1.7),
                r(1.3),
                false,
                heading.with_alpha(0.5),
                Align::Center,
            );
            self.draw_metadata(canvas, ui, meta, fx);
        }
        if let Some(panel) = l.panel {
            canvas.rounded_rect(S, panel, r(0.6), HUD_BG);
            let small = r(1.0);
            let light = Rgba::hex(0xeeeeee);
            if let Some(tr) = l.zone_title {
                text_line(
                    canvas,
                    &t("ingame.puzzleEditorSettings.zoneTitle").to_uppercase(),
                    tr.x,
                    tr.y,
                    r(1.3),
                    small,
                    false,
                    light,
                    Align::Left,
                );
            }
            let values = [world.mode.zone_width, world.mode.zone_height];
            let labels = [
                t("ingame.puzzleEditorSettings.zoneWidth"),
                t("ingame.puzzleEditorSettings.zoneHeight"),
            ];
            for i in 0..2 {
                if let (Some(lr), Some(vr)) = (l.zone_labels[i], l.zone_values[i]) {
                    text_line(
                        canvas,
                        &labels[i],
                        lr.x,
                        lr.y,
                        lr.h,
                        small,
                        false,
                        light,
                        Align::Left,
                    );
                    text_line(
                        canvas,
                        &values[i].to_string(),
                        vr.x + vr.w / 2.0,
                        vr.y,
                        vr.h,
                        small,
                        false,
                        light,
                        Align::Center,
                    );
                }
            }
            for (target, rect) in &l.targets {
                let (label, size) = match target {
                    Target::ZoneWidth(d) | Target::ZoneHeight(d) => {
                        (if *d < 0 { "-" } else { "+" }.to_string(), r(1.3))
                    }
                    Target::Trim => (t("ingame.puzzleEditorSettings.trimZone"), small),
                    Target::ClearItems => (t("ingame.puzzleEditorSettings.clearItems"), small),
                    Target::Reset => (t("ingame.puzzleEditorSettings.resetPuzzle"), small),
                    _ => continue,
                };
                let o = opacity(*target);
                let start = canvas.list.len();
                canvas.rounded_rect(S, *rect, r(0.48), BLUE.with_alpha(o));
                let line = if size > small { r(1.7) } else { r(1.3) };
                text_line(
                    canvas,
                    &label.to_uppercase(),
                    rect.x + rect.w / 2.0,
                    rect.y + (rect.h - line) / 2.0,
                    line,
                    size,
                    false,
                    Rgba::WHITE.with_alpha(o),
                    Align::Center,
                );
                Self::styled_press(canvas, start, fx(*target), *rect);
            }
        }
    }

    fn draw_metadata(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        meta: &PuzzleMeta,
        fx: &dyn Fn(Target) -> Amounts,
    ) {
        let r = |v: f32| ui.r(v);
        let Some(m) = Self::metadata_layout(canvas, ui, Some(meta)) else {
            return;
        };
        let dark = self.dark;
        let (px, py, downloads, likes, dw) = m.plays;
        let start = canvas.list.len();
        let icon_px = (r(0.8) * canvas.dpr).round() as u32;
        for (x, text, icon) in [
            (px, &downloads, "icons/puzzle_plays.png"),
            (px + dw + r(1.0), &likes, "icons/puzzle_upvotes.png"),
        ] {
            if let Some(region) = canvas.assets.ui_image(icon, icon_px, icon_px) {
                canvas.sprite(
                    S,
                    &region,
                    Rect::new(x + r(0.2), py + (r(1.3) - r(0.8)) / 2.0, r(0.8), r(0.8)),
                    Rgba::WHITE.with_alpha(0.8),
                );
            }
            text_line(
                canvas,
                text,
                x + r(1.4),
                py,
                r(1.3),
                r(1.0),
                crate::hud::DOM_BOLD,
                Rgba::BLACK.with_alpha(0.7 * 0.8),
                Align::Left,
            );
        }
        if dark {
            canvas.list.invert_from(start);
        }
        let value_color = if dark { DARK_INFO_TEXT } else { INFO_TEXT };
        for (y, (label, value)) in &m.info {
            text_line(
                canvas,
                &label.to_uppercase(),
                r(1.0),
                *y,
                r(0.9),
                r(0.8),
                false,
                ACCENT_DARK,
                Align::Left,
            );
            text_line(
                canvas,
                value,
                r(1.0),
                y + r(0.9),
                r(1.3),
                r(1.0),
                false,
                value_color,
                Align::Left,
            );
        }
        for (target, rect, label, size, bg) in [
            (
                Target::Share,
                m.share,
                t("ingame.puzzleEditorSettings.share"),
                r(1.0),
                BLUE,
            ),
            (
                Target::Report,
                m.report,
                t("ingame.puzzleEditorSettings.report"),
                r(0.8),
                ACCENT_DARK,
            ),
        ] {
            let a = fx(target);
            let o = a.hover_mix(1.0, 0.9);
            let start = canvas.list.len();
            canvas.rounded_rect(S, rect, r(0.48), bg.with_alpha(o));
            let line = if size < r(1.0) { r(0.9) } else { r(1.3) };
            text_line(
                canvas,
                &label.to_uppercase(),
                rect.x + rect.w / 2.0,
                rect.y + r(0.3),
                line,
                size,
                false,
                Rgba::WHITE.with_alpha(o),
                Align::Center,
            );
            Self::styled_press(canvas, start, a, rect);
        }
    }

    fn completion_layout(
        canvas: &Canvas,
        ui: &Ui,
        hud: &PuzzleHud,
        _c: &Completion,
    ) -> CompletionLayout {
        let r = |v: f32| ui.r(v);
        let labels = hud.completion_buttons();
        // `.buttonBar > button`: `min-width: 10rem; padding: 0.8rem
        // 1.6rem; margin: 0 0.6rem`, `ButtonText`.
        let widths: Vec<f32> = labels
            .iter()
            .map(|s| {
                (canvas.measure(S, &s.to_uppercase(), r(1.4), false) + r(3.2)).max(r(10.0) + r(3.2))
            })
            .collect();
        let bar_w: f32 = widths.iter().sum::<f32>() + widths.len() as f32 * r(1.2);
        let button_h = r(1.8) + r(1.6);
        // The dialog: padding 3rem; title (2.4rem line, 4rem under it),
        // the like step (title line, buttons with 1rem margins, 1rem
        // under it), then the bar 2rem down.
        let content_h =
            r(2.4) + r(4.0) + r(1.3) + r(1.0) + r(6.0) + r(1.0) + r(1.0) + r(2.0) + button_h;
        let top = (ui.h - content_h) / 2.0;
        let title_top = top;
        let like_title_top = title_top + r(2.4) + r(4.0);
        let like = Rect::new(
            ui.w / 2.0 - r(3.0),
            like_title_top + r(1.3) + r(1.0),
            r(6.0),
            r(6.0),
        );
        let bar_top = like.y + like.h + r(1.0) + r(1.0) + r(2.0);
        let mut x = (ui.w - bar_w) / 2.0 + r(0.6);
        let mut buttons = Vec::new();
        for w in widths {
            buttons.push(Rect::new(x, bar_top, w, button_h));
            x += w + r(1.2);
        }
        CompletionLayout {
            title_top,
            like_title_top,
            like,
            buttons,
        }
    }

    fn completion_buttons(&self) -> Vec<String> {
        let mut labels = vec![
            t("ingame.puzzleCompletion.continueBtn"),
            t("ingame.puzzleCompletion.menuBtn"),
        ];
        if !self.next_puzzles.is_empty() {
            labels.push(t("ingame.puzzleCompletion.nextPuzzle"));
        }
        labels
    }

    fn draw_completion(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        c: &Completion,
        fx: &dyn Fn(Target) -> Amounts,
        now: f64,
    ) {
        let r = |v: f32| ui.r(v);
        let t_since = (now - c.shown_at) as f32;
        let all_start = canvas.list.len();
        Hud::draw_dialog_pattern(canvas, ui, Rgba::from_rgba(0x33, 0x35, 0x38, 0.95));
        let d = Self::completion_layout(canvas, ui, self, c);
        let dialog_start = canvas.list.len();
        let vh = ui.h / 100.0;
        let vw = ui.w / 100.0;
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &t("ingame.puzzleCompletion.title").to_uppercase(),
            ui.w / 2.0,
            d.title_top,
            r(2.4),
            r(3.0),
            false,
            GREEN,
            Align::Center,
        );
        let drop = crate::hud::keyframes(
            &[(0.0, -50.0), (0.5, 5.0), (0.75, -2.0), (1.0, 0.0)],
            t_since / 0.5,
        );
        canvas.list.translate_from(title_start, 0.0, drop * vh);
        let contents_start = canvas.list.len();
        text_line(
            canvas,
            &t("ingame.puzzleCompletion.titleLike"),
            ui.w / 2.0,
            d.like_title_top,
            r(1.3),
            r(1.0),
            false,
            Rgba::WHITE,
            Align::Center,
        );
        // The heart: a 6rem circle, 0.4 opacity until liked (0.5 hovered),
        // red once liked with a pop.
        let like_start = canvas.list.len();
        let like = fx(Target::Like);
        let alpha = if c.liked {
            1.0
        } else {
            like.hover_mix(0.4, 0.5)
        };
        if c.liked {
            canvas.rounded_rect(S, d.like, r(3.0), RED);
        }
        let icon = r(6.0) * 0.6;
        let px = (icon * canvas.dpr).round() as u32;
        if let Some(region) = canvas
            .assets
            .ui_image("icons/puzzle_action_liked_yes.png", px, px)
        {
            let cx = d.like.x + d.like.w / 2.0;
            let cy = d.like.y + (d.like.h - icon) * 0.55 + icon / 2.0;
            canvas.sprite(
                S,
                &region,
                Rect::new(cx - icon / 2.0, cy - icon / 2.0, icon, icon),
                Rgba::WHITE,
            );
        }
        canvas.list.fade_from(like_start, alpha);
        if c.liked {
            let k = crate::hud::keyframes(
                &[(0.0, 0.0), (0.5, 1.2), (1.0, 1.0)],
                ((now - c.liked_at) / 0.3) as f32,
            );
            // `.pressed`: `animation: none`, so a press ends the pop.
            if like.press == 0.0 {
                let (cx, cy) = d.like.center();
                canvas.list.scale_from(like_start, cx, cy, k);
            }
        }
        Self::styled_press(canvas, like_start, like, d.like);
        let labels = self.completion_buttons();
        for (i, (rect, label)) in d.buttons.iter().zip(&labels).enumerate() {
            let target = [Target::Continue, Target::Menu, Target::CompleteNext][i];
            let bg = if i == 2 { GREEN } else { Rgba::hex(0x555555) };
            let a = fx(target);
            let o = a.hover_mix(1.0, 0.9);
            let start = canvas.list.len();
            canvas.rounded_rect(S, *rect, r(0.48), bg.with_alpha(o));
            text_line(
                canvas,
                &label.to_uppercase(),
                rect.x + rect.w / 2.0,
                rect.y + r(0.8),
                r(1.8),
                r(1.4),
                false,
                Rgba::WHITE.with_alpha(o),
                Align::Center,
            );
            Self::styled_press(canvas, start, a, *rect);
        }
        let swing = crate::hud::keyframes(
            &[(0.0, -100.0), (0.5, 5.0), (0.75, -2.0), (1.0, 0.0)],
            t_since / 0.5,
        );
        canvas.list.translate_from(contents_start, swing * vw, 0.0);
        canvas
            .list
            .fade_from(dialog_start, crate::hud::ease(t_since / 0.5));
        canvas
            .list
            .fade_from(all_start, crate::hud::ease(t_since / 0.1));
    }
}

struct Metadata {
    /// x, y, downloads, likes, the downloads' width.
    plays: (f32, f32, String, String, f32),
    info: Vec<(f32, (String, String))>,
    share: Rect,
    report: Rect,
}

struct CompletionLayout {
    title_top: f32,
    like_title_top: f32,
    like: Rect,
    buttons: Vec<Rect>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_format_like_upstream() {
        assert_eq!(format_seconds(5.2), "6s");
        assert_eq!(format_seconds(125.0), "2m 5s");
        assert_eq!(format_seconds(3725.0), "1h 2m");
    }

    #[test]
    fn the_editor_shows_review_and_the_zone_buttons() {
        use shapez_sim::puzzle::GameMode;
        let world = World::new_puzzle(1, GameMode::puzzle_edit());
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        let hud = PuzzleHud::new(None, Vec::new());
        for name in [
            "back",
            "review",
            "zone-width+",
            "zone-height-",
            "trim",
            "reset",
        ] {
            assert!(hud.rect_of(&canvas, &world, name).is_some(), "{name}");
        }
        assert!(hud.rect_of(&canvas, &world, "share").is_none());
        // The review button hugs the right edge: 1rem + 0.3rem in.
        let review = hud.rect_of(&canvas, &world, "review").unwrap();
        assert!((review.x + review.w - (1280.0 - 1.3 * 13.68)).abs() < 0.01);
    }
}
