//! The deterministic tick clock: upstream `game_time.js` (`GameTime`) and
//! `dynamic_tickrate.js` (`DynamicTickrate`).
//!
//! Upstream's render loop calls `GameTime.performTicks(frameDeltaMs, update)`
//! once per frame. The frame time goes into a budget; every whole logic tick
//! that fits is run and advances in-game time by exactly `1 / tickRate`
//! seconds. The simulation therefore only ever sees fixed steps, which is what
//! makes it deterministic. The float arithmetic here is upstream's, operation
//! for operation (for example, a 1000 ms frame at 60 Hz runs two ticks, not
//! sixty, because the budget is clamped to three ticks' worth first).
//!
//! `DynamicTickrate` measures how long ticks take, but its code that would
//! change the tick rate from those measurements is commented out upstream, so
//! the tick rate only ever comes from the settings (or a game mode's fixed
//! rate). The timing measurements are not simulation state and are not kept.

/// `MAX_LOGIC_STEPS_IN_QUEUE` in game_time.js.
pub const MAX_LOGIC_STEPS_IN_QUEUE: f64 = 3.0;

/// `DynamicTickrate`: the current tick rate and the derived tick lengths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicTickrate {
    /// `currentTickRate` (ticks per second). The setting `refreshRate`
    /// defaults to 60; puzzle mode fixes it at 300.
    pub current_tick_rate: f64,
    /// `deltaMs = 1000.0 / currentTickRate`.
    pub delta_ms: f64,
    /// `deltaSeconds = 1.0 / currentTickRate`.
    pub delta_seconds: f64,
}

impl DynamicTickrate {
    /// `new DynamicTickrate(root)` with the desired tick rate.
    pub fn new(rate: f64) -> DynamicTickrate {
        let mut t = DynamicTickrate {
            current_tick_rate: 0.0,
            delta_ms: 0.0,
            delta_seconds: 0.0,
        };
        t.set_tick_rate(rate);
        t
    }

    /// `setTickRate(rate)`.
    pub fn set_tick_rate(&mut self, rate: f64) {
        self.current_tick_rate = rate;
        self.delta_ms = 1000.0 / self.current_tick_rate;
        self.delta_seconds = 1.0 / self.current_tick_rate;
    }
}

/// `GameTime`: in-game time and the not-yet-simulated frame time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GameTime {
    /// `timeSeconds`: in-game seconds (`now()`). Saved in savegames.
    pub time_seconds: f64,
    /// `logicTimeBudget`: frame milliseconds not yet turned into ticks.
    pub logic_time_budget: f64,
}

impl GameTime {
    /// `now()`.
    pub fn now(&self) -> f64 {
        self.time_seconds
    }

    /// `internalAddDeltaToBudget(deltaMs)`. `paused` is
    /// `root.hud.shouldPauseGame()`.
    pub fn add_delta_to_budget(&mut self, delta_ms: f64, paused: bool, tickrate: &DynamicTickrate) {
        if paused {
            self.logic_time_budget = 0.0;
        } else {
            self.logic_time_budget += delta_ms;
        }
        let max_logic_steps = f64::max(
            3.0,
            (MAX_LOGIC_STEPS_IN_QUEUE * tickrate.current_tick_rate) / 60.0,
        );
        if self.logic_time_budget > tickrate.delta_ms * max_logic_steps {
            self.logic_time_budget = tickrate.delta_ms * max_logic_steps;
        }
    }

    /// One step of the `performTicks` loop: if a whole tick fits in the
    /// budget, takes it out and returns `true`. The caller then runs the
    /// tick and calls [`GameTime::advance_clock`].
    pub fn take_tick(&mut self, tickrate: &DynamicTickrate) -> bool {
        if self.logic_time_budget >= tickrate.delta_ms {
            self.logic_time_budget -= tickrate.delta_ms;
            true
        } else {
            false
        }
    }

    /// The end of a `performTicks` iteration: "Step game time".
    pub fn advance_clock(&mut self, tickrate: &DynamicTickrate) {
        self.time_seconds += tickrate.delta_seconds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(time: &mut GameTime, rate: &DynamicTickrate, ms: f64) -> u64 {
        time.add_delta_to_budget(ms, false, rate);
        let mut n = 0;
        while time.take_tick(rate) {
            n += 1;
            time.advance_clock(rate);
        }
        n
    }

    #[test]
    fn one_frame_of_delta_ms_is_one_tick() {
        let rate = DynamicTickrate::new(60.0);
        let mut t = GameTime::default();
        for _ in 0..10 {
            assert_eq!(frame(&mut t, &rate, rate.delta_ms), 1);
        }
        assert_eq!(t.logic_time_budget, 0.0);
    }

    #[test]
    fn long_frames_are_clamped_to_three_ticks() {
        let rate = DynamicTickrate::new(60.0);
        let mut t = GameTime::default();
        // Clamped to 3 * deltaMs = 50.00000000000001, then float residue
        // leaves less than a tick after the second one.
        assert_eq!(frame(&mut t, &rate, 1000.0), 2);
        let fast = DynamicTickrate::new(240.0);
        let mut t = GameTime::default();
        assert_eq!(frame(&mut t, &fast, 1000.0), 12);
    }
}
