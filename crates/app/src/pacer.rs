//! Frame pacing: steady frame times for a display that shows frames at a
//! steady rate.
//!
//! A browser hands `requestAnimationFrame` the time of the display's
//! refresh, so on a 60 Hz screen upstream's every frame advances the game
//! by 16.67 ms. Here the frame's time is read when the frame starts, which
//! wobbles by a millisecond or two with what the last frame cost and when
//! the GPU let go of its buffer, though the screen still shows one frame
//! per refresh. The game runs on fixed steps (the camera at 240 a second,
//! the factory at 60 ticks), so a 15.4 ms frame takes three camera steps
//! and maybe no tick, and the next 17.9 ms one takes five and two ticks:
//! panning, zooming and every belt shudder though nothing dropped a frame.
//! [`Pacer`] rounds each frame time to whole refreshes and carries what it
//! rounded off into the next frame, so the game sees the refreshes the
//! player sees and never drifts from real time.

/// How far off a whole number of refreshes a frame time may be and still
/// be rounded to it. Past that (a hitch, a slower display than reported,
/// frames not tied to refreshes) times pass through as measured.
const SNAP: f64 = 0.25;
/// Frame times kept to estimate the refresh period where the display
/// doesn't report one.
const HISTORY: usize = 31;

#[derive(Debug, Clone)]
pub struct Pacer {
    /// The display's refresh period in ms, if it reports one.
    reported: Option<f64>,
    /// The first measured frame times (ms), for the estimate.
    history: Vec<f64>,
    /// The estimated refresh period (ms): the median of the first frames,
    /// then a slow average of the frames near it.
    estimate: Option<f64>,
    /// Measured time not yet handed to the game (ms, about half a period
    /// at most either way).
    debt: f64,
}

impl Pacer {
    /// `refresh_hz`: the display's refresh rate, if known.
    pub fn new(refresh_hz: Option<f64>) -> Pacer {
        let mut pacer = Pacer {
            reported: None,
            history: Vec::with_capacity(HISTORY),
            estimate: None,
            debt: 0.0,
        };
        pacer.set_refresh(refresh_hz);
        pacer
    }

    /// The window moved to a display with this refresh rate.
    pub fn set_refresh(&mut self, refresh_hz: Option<f64>) {
        self.reported = refresh_hz
            .filter(|hz| (24.0..=500.0).contains(hz))
            .map(|hz| 1000.0 / hz);
    }

    /// The display's reported refresh period (ms), if it reports one.
    pub fn reported_period(&self) -> Option<f64> {
        self.reported
    }

    /// Updates the estimate with a measured frame time.
    fn estimate(&mut self, dt: f64) {
        match self.estimate {
            None => {
                self.history.push(dt);
                if self.history.len() == HISTORY {
                    let mut sorted = std::mem::take(&mut self.history);
                    sorted.sort_by(f64::total_cmp);
                    let median = sorted[HISTORY / 2];
                    if (2.0..=42.0).contains(&median) {
                        self.estimate = Some(median);
                    }
                }
            }
            // Each frame's wobble is undone by the next, so the average of
            // the frames that took one refresh closes in on the period.
            Some(p) if (dt / p - 1.0).abs() <= SNAP => {
                self.estimate = Some(p + (dt - p) * 0.05);
            }
            Some(_) => {}
        }
    }

    /// The game time for a frame that measured `dt` ms.
    pub fn pace(&mut self, dt: f64) -> f64 {
        if self.reported.is_none() {
            self.estimate(dt);
        }
        let Some(period) = self.reported.or(self.estimate) else {
            return dt;
        };
        let total = dt + self.debt;
        let whole = (dt / period).round();
        if whole < 1.0 || (dt / period - whole).abs() > SNAP {
            // Not tied to the refreshes: as measured, with what was carried.
            self.debt = 0.0;
            return total.max(0.0);
        }
        // With the carried time this can be one refresh more or fewer.
        let paced = (total / period).round().max(1.0) * period;
        self.debt = total - paced;
        paced
    }

    /// Forget the carried time (after a stall or a hidden window).
    pub fn reset(&mut self) {
        self.debt = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frame times wobbling around 60 Hz, as measured at a frame's start.
    fn wobbly(n: usize) -> Vec<f64> {
        let period = 1000.0 / 60.0;
        // A fixed pseudo-random wobble of up to 1.8 ms, each frame's error
        // undone by the next (the display still shows one per refresh).
        let mut x = 12345u32;
        let mut last = 0.0;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let e = ((x >> 16) % 3600) as f64 / 1000.0 - 1.8;
                let dt = period + e - last;
                last = e;
                dt
            })
            .collect()
    }

    /// The camera's fixed steps per frame (`Controls::update`).
    fn steps(times: &[f64]) -> Vec<u32> {
        let step = 1000.0 / 240.0;
        let mut bucket = 0.0;
        times
            .iter()
            .map(|dt| {
                bucket += dt.min(33.0);
                let mut n = 0;
                while bucket > step {
                    bucket -= step;
                    n += 1;
                }
                n
            })
            .collect()
    }

    #[test]
    fn wobbly_frames_take_four_camera_steps_each_once_paced() {
        let raw = wobbly(600);
        // Measured as is, the steps per frame jump between 3 and 5.
        let unpaced = steps(&raw);
        assert!(unpaced.iter().any(|&n| n != 4));
        let mut pacer = Pacer::new(Some(60.0));
        let paced: Vec<f64> = raw.iter().map(|&dt| pacer.pace(dt)).collect();
        // A few at the very start may land on either side of a step; then
        // every frame is four steps, as in a browser.
        assert!(steps(&paced)[2..].iter().all(|&n| n == 4));
        // And the game keeps real time.
        let real: f64 = raw.iter().sum();
        let game: f64 = paced.iter().sum();
        assert!((real - game).abs() < 1000.0 / 120.0, "{real} vs {game}");
    }

    #[test]
    fn the_refresh_is_estimated_where_the_display_reports_none() {
        let raw = wobbly(600);
        let mut pacer = Pacer::new(None);
        let paced: Vec<f64> = raw.iter().map(|&dt| pacer.pace(dt)).collect();
        let late = &steps(&paced)[120..];
        assert!(late.iter().all(|&n| n == 4), "{late:?}");
    }

    #[test]
    fn a_dropped_frame_is_two_refreshes_and_a_hitch_passes_through() {
        let mut pacer = Pacer::new(Some(60.0));
        assert!((pacer.pace(33.0) - 2000.0 / 60.0).abs() < 1e-9);
        let mut pacer = Pacer::new(Some(60.0));
        assert_eq!(pacer.pace(250.0 / 6.0), 250.0 / 6.0);
        // Frames faster than the display (no vsync) aren't stretched.
        let mut pacer = Pacer::new(Some(60.0));
        assert_eq!(pacer.pace(4.0), 4.0);
    }

    #[test]
    fn a_wrongly_reported_rate_drifts_into_extra_refreshes_not_lost_time() {
        // The display reports 60 Hz but shows 59.94: the carried time
        // grows until a frame counts two refreshes.
        let mut pacer = Pacer::new(Some(60.0));
        let real = 1000.0 / 59.94;
        let game: f64 = (0..6000).map(|_| pacer.pace(real)).sum();
        assert!((game - real * 6000.0).abs() < 1000.0 / 60.0);
    }
}
