//! `hud/parts/debug_info.js` (F4, `toggleFPSInfo`) and the measuring half
//! of `dynamic_tickrate.js`: the tick rate, the average tick length and
//! frame rate, and in its detailed mode the tiles under the pointer and the
//! camera, at the bottom right.

use std::time::Instant;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::text::Align;

use crate::hud::{Ui, text_line};

const S: Space = Space::Screen;

/// `fpsAccumulationTime` (ms).
const FPS_ACCUMULATION_TIME: f64 = 1000.0;
/// `UPDATE_INTERVAL_SECONDS`: how often the labels change.
const UPDATE_INTERVAL_SECONDS: f64 = 0.25;

/// `enumDebugOverlayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Disabled,
    Regular,
    Detailed,
}

impl Mode {
    /// `enumDebugOverlayModeNext`.
    pub fn next(self) -> Mode {
        match self {
            Mode::Disabled => Mode::Regular,
            Mode::Regular => Mode::Detailed,
            Mode::Detailed => Mode::Disabled,
        }
    }
}

/// `DynamicTickrate`'s measurements (its tick rate lives in the world).
#[derive(Debug, Clone)]
pub struct Meter {
    start: Instant,
    captured_ticks: Vec<f64>,
    /// `averageTickDuration` (ms).
    pub average_tick_duration: f64,
    accumulated_fps: u32,
    accumulated_fps_last_update: f64,
    /// `averageFps`.
    pub average_fps: f64,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter {
            start: Instant::now(),
            captured_ticks: Vec::new(),
            average_tick_duration: 0.0,
            accumulated_fps: 0,
            accumulated_fps_last_update: 0.0,
            average_fps: 60.0,
        }
    }
}

impl Meter {
    /// `performance.now()`.
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// `onFrameRendered`.
    pub fn on_frame_rendered(&mut self) {
        self.accumulated_fps += 1;
        let now = self.now();
        if now - self.accumulated_fps_last_update > FPS_ACCUMULATION_TIME {
            self.average_fps = self.accumulated_fps as f64 / FPS_ACCUMULATION_TIME * 1000.0;
            self.accumulated_fps = 0;
            self.accumulated_fps_last_update = now;
        }
    }

    /// `beginTick`: every two seconds' worth of ticks, the average of
    /// them without the first and next to last ten after a sort (`sort()`
    /// compares the numbers as strings).
    pub fn begin_tick(&mut self, tick_rate: f64) -> Instant {
        if self.captured_ticks.len() as f64 > tick_rate * 2.0 {
            let t = &mut self.captured_ticks;
            t.sort_by_key(|d| d.to_string());
            t.drain(0..10.min(t.len()));
            let at = t.len().saturating_sub(11);
            let end = (at + 10).min(t.len());
            t.drain(at..end);
            let sum: f64 = t.iter().sum();
            self.average_tick_duration = sum / t.len() as f64;
            t.clear();
        }
        Instant::now()
    }

    /// `endTick`.
    pub fn end_tick(&mut self, started: Instant) {
        self.captured_ticks
            .push(started.elapsed().as_secs_f64() * 1000.0);
    }
}

/// `${G_BUILD_VERSION} @ ${G_APP_ENVIRONMENT} @ ${G_BUILD_COMMIT_HASH}`
/// of a release build.
pub fn version() -> String {
    format!(
        "{} @ release @ {}",
        env!("CARGO_PKG_VERSION"),
        option_env!("SHAPEZ_COMMIT").unwrap_or("unknown")
    )
}

/// `round2Digits` / `round3Digits`, printed as JavaScript prints numbers.
fn round_digits(v: f64, digits: i32) -> String {
    let f = 10f64.powi(digits);
    let r = (v * f).round() / f;
    if r.is_infinite() {
        if r > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else if r.is_nan() {
        "NaN".to_string()
    } else {
        format!("{r}")
    }
}

/// The overlay's text, rebuilt every quarter second.
#[derive(Debug, Clone, Default)]
pub struct DebugInfo {
    /// `trackedMode`.
    pub mode: Mode,
    last_tick: f64,
    tick_rate: String,
    tick_duration: String,
    fps: String,
    mouse: (i32, i32),
    camera: (i32, i32),
}

impl DebugInfo {
    /// `cycleModes`.
    pub fn cycle(&mut self) {
        self.mode = self.mode.next();
    }

    /// `update`: the labels every 0.25 s of real time, the tiles every
    /// frame in the detailed mode.
    pub fn update(
        &mut self,
        meter: &Meter,
        tick_rate: f64,
        now: f64,
        mouse_tile: (i32, i32),
        camera_tile: (i32, i32),
    ) {
        if self.mode == Mode::Disabled {
            return;
        }
        if now - self.last_tick > UPDATE_INTERVAL_SECONDS {
            self.last_tick = now;
            self.tick_rate = format!("Tickrate: {}", round_digits(tick_rate, 10));
            self.fps = format!(
                "FPS: {} ({} ms)",
                meter.average_fps.round(),
                round_digits(1000.0 / meter.average_fps, 2)
            );
            self.tick_duration =
                format!("Tick: {}ms", round_digits(meter.average_tick_duration, 3));
        }
        if self.mode == Mode::Detailed {
            self.mouse = mouse_tile;
            self.camera = camera_tile;
        }
    }

    /// The lines, top to bottom: the plain text and its `<code>` parts.
    fn lines(&self, version: &str) -> Vec<(String, Vec<String>)> {
        let mut lines = vec![
            (self.tick_rate.clone(), vec![]),
            (self.tick_duration.clone(), vec![]),
            (self.fps.clone(), vec![]),
        ];
        if self.mode == Mode::Detailed {
            for (name, (x, y)) in [("Mouse: ", self.mouse), ("Camera: ", self.camera)] {
                lines.push((name.to_string(), vec![x.to_string(), y.to_string()]));
            }
        }
        lines.push((version.to_string(), vec![]));
        lines
    }

    /// `#ingame_HUD_DebugInfo`: right-aligned at 0.5rem from the bottom
    /// right corner, 15px bold white lines 2px apart with a soft shadow;
    /// `<code>` parts are 14px on a #333 box at least 30px wide.
    pub(crate) fn draw(&self, canvas: &mut Canvas, ui: &Ui, version: &str) {
        if self.mode == Mode::Disabled {
            return;
        }
        let white = Rgba::hex(0xffffff);
        // `text-shadow: 1px 1px 3px rgba(#000, 0.4)`: one offset copy (the
        // blur spreads it, so it is fainter).
        let shadow = Rgba::from_rgba(0, 0, 0, 0.25);
        let code_bg = Rgba::hex(0x333333);
        let lines = self.lines(version);
        let line_h = |codes: &[String]| if codes.is_empty() { 15.0 } else { 17.0 };
        let total: f32 =
            lines.iter().map(|(_, c)| line_h(c)).sum::<f32>() + 2.0 * (lines.len() - 1) as f32;
        let right = ui.w - ui.r(0.5);
        let mut top = ui.h - ui.r(0.5) - total;
        for (text, codes) in &lines {
            let h = line_h(codes);
            if codes.is_empty() {
                for (dx, color) in [(1.0, shadow), (0.0, white)] {
                    text_line(
                        canvas,
                        text,
                        right + dx,
                        top + dx,
                        h,
                        15.0,
                        true,
                        color,
                        Align::Right,
                    );
                }
            } else {
                // "Name: <code>x</code> / <code>y</code>", laid out from the
                // right.
                let boxes: Vec<f32> = codes
                    .iter()
                    .map(|c| (canvas.measure(S, c, 14.0, true) + 2.0).max(30.0))
                    .collect();
                let sep = " / ";
                let sep_w = canvas.measure(S, sep, 15.0, true);
                let name_w = canvas.measure(S, text, 15.0, true);
                let width = name_w + boxes[0] + sep_w + boxes[1];
                let mut x = right - width;
                let piece = |canvas: &mut Canvas, s: &str, x: f32| {
                    for (dx, color) in [(1.0, shadow), (0.0, white)] {
                        text_line(
                            canvas,
                            s,
                            x + dx,
                            top + dx,
                            h,
                            15.0,
                            true,
                            color,
                            Align::Left,
                        );
                    }
                };
                piece(canvas, text, x);
                x += name_w;
                for (i, code) in codes.iter().enumerate() {
                    let b = Rect::new(x, top, boxes[i], h);
                    canvas.rounded_rect(S, b, 3.0, code_bg);
                    text_line(
                        canvas,
                        code,
                        x + b.w / 2.0,
                        top,
                        h,
                        14.0,
                        true,
                        white,
                        Align::Center,
                    );
                    x += boxes[i];
                    if i == 0 {
                        piece(canvas, sep, x);
                        x += sep_w;
                    }
                }
            }
            top += h + 2.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cycle_off_regular_detailed() {
        let mut info = DebugInfo::default();
        assert_eq!(info.mode, Mode::Disabled);
        info.cycle();
        assert_eq!(info.mode, Mode::Regular);
        info.cycle();
        assert_eq!(info.mode, Mode::Detailed);
        info.cycle();
        assert_eq!(info.mode, Mode::Disabled);
    }

    #[test]
    fn labels_print_like_javascript() {
        let mut info = DebugInfo::default();
        info.cycle();
        let meter = Meter::default();
        info.update(&meter, 60.0, 1.0, (0, 0), (0, 0));
        assert_eq!(info.tick_rate, "Tickrate: 60");
        assert_eq!(info.fps, "FPS: 60 (16.67 ms)");
        assert_eq!(info.tick_duration, "Tick: 0ms");
        assert_eq!(round_digits(0.12345, 3), "0.123");
        assert_eq!(round_digits(1000.0 / 0.0, 2), "Infinity");
    }

    #[test]
    fn the_tick_average_drops_the_string_sorted_ends() {
        // 2 * 10 ticks per second + 1: 21 ticks of 1..=21 ms.
        let mut meter = Meter {
            captured_ticks: (1..=21).map(f64::from).collect(),
            ..Default::default()
        };
        meter.begin_tick(10.0);
        // Sorted as strings: 1, 10, 11, ..., 19, 2, 20, 21, 3, ..., 9.
        // Without the first ten (1, 10..18) and the ten before the last
        // (19, 2, 20, 21, 3..8): 9 is left.
        assert_eq!(meter.average_tick_duration, 9.0);
        assert!(meter.captured_ticks.is_empty());
    }
}
