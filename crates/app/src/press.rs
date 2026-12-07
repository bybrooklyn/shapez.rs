//! How upstream's buttons react to the pointer: `ClickDetector`
//! (`core/click_detector.js`) and the CSS states it drives.
//!
//! - A press starts on mouse down over the element: it gets the detector's
//!   class (`pressed`, which `.pressed:not(.noPressEffect)` makes
//!   `transform: scale(0.98)`, more for some elements) and its click sound
//!   plays then, not on release.
//! - Leaving the element while held (`mouseout`) cancels the press: the
//!   class comes off, and releasing does nothing, even back over it.
//! - Releasing over it removes the class and clicks.
//! - `:hover` and the pressed class change the element's styles through
//!   its CSS `transition`s (mostly `opacity 0.12s ease-in-out`; a few
//!   elements also ease `transform`, so their press-down eases in too).
//!
//! [`Fx`] keeps each element's hover and press amounts (0 to 1) as CSS
//! transitions do, from what each frame sees; the screens mix their own
//! values with them (`opacity: 0.7` to `0.9`, `scale(1)` to `scale(0.9)`).
//! The timings per element are in upstream's computed styles
//! (`tools/parity/upstream_clicks.mjs` lists them).

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};

use crate::dialogs::ease_in_out;

/// How long an element's `:hover` and pressed changes take (its CSS
/// `transition` on the properties they change), in seconds; 0 is instant
/// (`transition: all`, which is `all 0s`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub hover: f64,
    pub press: f64,
}

impl Timing {
    /// `.styledButton`: `transition: opacity 0.12s ease-in-out`, and no
    /// transition on `transform`, so the press-down is instant.
    pub const STYLED: Timing = Timing {
        hover: 0.12,
        press: 0.0,
    };
    /// Both eased over 0.12 s (`transition: opacity 0.12s, transform 0.12s`:
    /// the game menu's buttons, the toolbar's icons, the main menu's play
    /// and continue buttons).
    pub const EASED: Timing = Timing {
        hover: 0.12,
        press: 0.12,
    };
    /// Dialog and panel close buttons, the shop's buy and the statistics'
    /// buttons: `opacity 0.2s ease-in-out`.
    pub const SLOW_HOVER: Timing = Timing {
        hover: 0.2,
        press: 0.0,
    };
    /// `transition: all` (`all 0s`): links, waypoints, the locked toolbar
    /// icons.
    pub const INSTANT: Timing = Timing {
        hover: 0.0,
        press: 0.0,
    };
}

/// One CSS transition of a value between 0 and 1, eased `ease-in-out`.
#[derive(Debug, Clone, Copy)]
struct Transition {
    from: f32,
    to: f32,
    at: f64,
    duration: f64,
    /// The spec's reversing-adjusted start value and shortening factor
    /// (css-transitions-1 §3.1): turning back mid-way takes only as long
    /// as the way back is.
    reverse_start: f32,
    shortening: f32,
}

impl Transition {
    fn at_rest(value: f32) -> Self {
        Transition {
            from: value,
            to: value,
            at: f64::NEG_INFINITY,
            duration: 0.0,
            reverse_start: value,
            shortening: 1.0,
        }
    }

    fn progress(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        (((now - self.at) / self.duration) as f32).clamp(0.0, 1.0)
    }

    fn value(&self, now: f64) -> f32 {
        let e = ease_in_out(self.progress(now));
        self.from + (self.to - self.from) * e
    }

    /// Heads for `to` from wherever it is now.
    fn set(&mut self, to: f32, now: f64, duration: f64) {
        if to == self.to {
            return;
        }
        let current = self.value(now);
        let running = self.progress(now) < 1.0;
        if running && to == self.reverse_start {
            let eased = ease_in_out(self.progress(now));
            let factor = (eased * self.shortening + (1.0 - self.shortening))
                .abs()
                .clamp(0.0, 1.0);
            *self = Transition {
                from: current,
                to,
                at: now,
                duration: duration * factor as f64,
                reverse_start: self.to,
                shortening: factor,
            };
        } else {
            *self = Transition {
                from: current,
                to,
                at: now,
                duration,
                reverse_start: current,
                shortening: 1.0,
            };
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct State {
    hover: Transition,
    press: Transition,
    seen: f64,
}

/// Each element's hover and press amounts, eased as its CSS transitions
/// ease them. Drawing takes `&self`, so it lives in a `RefCell`.
#[derive(Debug, Clone)]
pub struct Fx<K> {
    states: RefCell<HashMap<K, State>>,
}

impl<K> Default for Fx<K> {
    fn default() -> Self {
        Fx {
            states: RefCell::new(HashMap::new()),
        }
    }
}

/// An element's hover and press amounts this frame, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Amounts {
    pub hover: f32,
    pub press: f32,
}

impl Amounts {
    /// A value going from `idle` to `hovered` (an opacity, a color
    /// channel) as the hover transition does.
    pub fn hover_mix(&self, idle: f32, hovered: f32) -> f32 {
        idle + (hovered - idle) * self.hover
    }

    /// `scale(1)` to the pressed scale.
    pub fn scale(&self, pressed: f32) -> f32 {
        1.0 + (pressed - 1.0) * self.press
    }
}

impl<K: Hash + Eq + Clone> Fx<K> {
    /// The element's amounts at `now`, given whether the pointer is over
    /// it and whether it is held this frame.
    pub fn get(&self, key: &K, hovered: bool, pressed: bool, timing: Timing, now: f64) -> Amounts {
        let mut states = self.states.borrow_mut();
        // Elements that went undrawn for a while start over at rest (a
        // panel closed and opened again shows no stale fade).
        if states.len() > 64 {
            states.retain(|_, s| now - s.seen < 1.0);
        }
        let s = states.entry(key.clone()).or_insert_with(|| State {
            hover: Transition::at_rest(0.0),
            press: Transition::at_rest(0.0),
            seen: now,
        });
        if now - s.seen > 1.0 {
            s.hover = Transition::at_rest(s.hover.to);
            s.press = Transition::at_rest(s.press.to);
        }
        s.seen = now;
        s.hover
            .set(if hovered { 1.0 } else { 0.0 }, now, timing.hover);
        s.press
            .set(if pressed { 1.0 } else { 0.0 }, now, timing.press);
        Amounts {
            hover: s.hover.value(now),
            press: s.press.value(now),
        }
    }

    /// Forgets every element (a screen opening afresh).
    pub fn clear(&self) {
        self.states.borrow_mut().clear();
    }
}

/// `ClickDetector`'s press: what is held, if anything. `T` is a screen's
/// target type.
#[derive(Debug, Clone, PartialEq)]
pub struct Press<T> {
    held: Option<T>,
}

impl<T> Default for Press<T> {
    fn default() -> Self {
        Press { held: None }
    }
}

impl<T: PartialEq + Clone> Press<T> {
    /// Mouse down over `target`.
    pub fn down(&mut self, target: Option<T>) {
        self.held = target;
    }

    /// The pointer moved over `target`: leaving the held element cancels
    /// it (`mouseout` → `cancelOngoingEvents`).
    pub fn moved(&mut self, target: Option<&T>) {
        if self.held.is_some() && self.held.as_ref() != target {
            self.held = None;
        }
    }

    /// Mouse up over `target`: the element clicked, if the press is still
    /// on and ends over it.
    pub fn up(&mut self, target: Option<&T>) -> Option<T> {
        let held = self.held.take()?;
        (Some(&held) == target).then_some(held)
    }

    pub fn cancel(&mut self) {
        self.held = None;
    }

    pub fn held(&self) -> Option<&T> {
        self.held.as_ref()
    }

    pub fn is(&self, target: &T) -> bool {
        self.held.as_ref() == Some(target)
    }
}

/// `transform: scale(k)` about the element's centre (`transform-origin:
/// 50% 50%`) on everything drawn since `start`: background, text and
/// children alike.
pub fn scale_drawn(canvas: &mut Canvas, start: usize, rect: Rect, k: f32) {
    if k != 1.0 {
        let (cx, cy) = rect.center();
        canvas.list.scale_from(start, cx, cy, k);
    }
}

/// A color going from `a` to `b` as a `background-color` transition does:
/// in premultiplied alpha (CSS Color 4), so fading in from a transparent
/// color doesn't drag its hue along.
pub fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let alpha = a.0[3] + (b.0[3] - a.0[3]) * k;
    let mut out = Rgba([0.0, 0.0, 0.0, alpha]);
    if alpha > 0.0 {
        for i in 0..3 {
            let pa = a.0[i] * a.0[3];
            let pb = b.0[i] * b.0[3];
            out.0[i] = (pa + (pb - pa) * k) / alpha;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_fade_in_premultiplied() {
        let clear = Rgba([1.0, 0.0, 0.0, 0.0]);
        let blue = Rgba([0.0, 0.0, 1.0, 0.4]);
        let m = mix(clear, blue, 0.5);
        assert!((m.0[3] - 0.2).abs() < 1e-6);
        assert!(m.0[0].abs() < 1e-6 && (m.0[2] - 1.0).abs() < 1e-6, "{m:?}");
    }

    #[test]
    fn a_hover_eases_in_over_its_duration() {
        let fx: Fx<u8> = Fx::default();
        assert_eq!(fx.get(&0, false, false, Timing::STYLED, 0.0).hover, 0.0);
        assert_eq!(fx.get(&0, true, false, Timing::STYLED, 1.0).hover, 0.0);
        let mid = fx.get(&0, true, false, Timing::STYLED, 1.06).hover;
        assert!((mid - 0.5).abs() < 1e-3, "{mid}");
        assert_eq!(fx.get(&0, true, false, Timing::STYLED, 1.12).hover, 1.0);
    }

    #[test]
    fn a_styled_buttons_press_is_instant_and_an_eased_one_is_not() {
        let fx: Fx<u8> = Fx::default();
        fx.get(&0, true, false, Timing::STYLED, 0.0);
        fx.get(&1, true, false, Timing::EASED, 0.0);
        assert_eq!(fx.get(&0, true, true, Timing::STYLED, 1.0).press, 1.0);
        assert_eq!(fx.get(&1, true, true, Timing::EASED, 1.0).press, 0.0);
        let p = fx.get(&1, true, true, Timing::EASED, 1.06).press;
        assert!((p - 0.5).abs() < 1e-3, "{p}");
    }

    #[test]
    fn turning_back_midway_takes_only_the_way_back() {
        let fx: Fx<u8> = Fx::default();
        fx.get(&0, false, false, Timing::EASED, 0.0);
        fx.get(&0, true, false, Timing::EASED, 1.0);
        // Halfway in, the pointer leaves: back to 0 in half the time.
        let half = fx.get(&0, false, false, Timing::EASED, 1.06).hover;
        assert!((half - 0.5).abs() < 1e-3);
        assert_eq!(fx.get(&0, false, false, Timing::EASED, 1.12).hover, 0.0);
    }

    #[test]
    fn leaving_the_held_element_cancels_the_press() {
        let mut p = Press::default();
        p.down(Some(1));
        p.moved(Some(&1));
        assert!(p.is(&1));
        p.moved(Some(&2));
        assert_eq!(p.held(), None);
        p.moved(Some(&1));
        assert_eq!(p.up(Some(&1)), None);
        p.down(Some(1));
        assert_eq!(p.up(Some(&1)), Some(1));
    }
}
