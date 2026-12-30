//! Times the frames of a game's own window, view by view. The same file is
//! compiled into both games of the drawing race (`tools/race/README.md`),
//! so both are measured by the same code.
//!
//! Each view is settled for a while, then every frame is timed from the
//! same point of one frame to the same point of the next, with vsync off:
//! what a frame costs, processor and graphics card together. The processor
//! time of every thread over the same stretch comes from the kernel
//! (`/proc/self/task/*/schedstat`), apart from the threads of a software
//! graphics driver (llvmpipe), which stand in for a graphics card.

use std::collections::BTreeMap;
use std::time::Instant;

/// What the camera and the menus do in a view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Over {
    Nothing,
    Shop,
    Statistics,
    Pause,
}

#[derive(Debug, Clone, Copy)]
pub struct View {
    pub name: &'static str,
    /// Logical pixels a tile covers, over 32.
    pub zoom: f32,
    /// How far the camera swings to each side of the center, in screen
    /// widths, once every six seconds.
    pub swing: f32,
    pub over: Over,
}

const fn view(name: &'static str, zoom: f32, swing: f32, over: Over) -> View {
    View {
        name,
        zoom,
        swing,
        over,
    }
}

/// The views raced, in order.
pub const VIEWS: [View; 9] = [
    view("factory", 1.6, 0.0, Over::Nothing),
    view("factory, panning", 1.6, 1.0, Over::Nothing),
    view("zoomed out", 0.92, 0.0, Over::Nothing),
    view("zoomed out, panning", 0.92, 1.0, Over::Nothing),
    view("map overview", 0.3, 0.0, Over::Nothing),
    view("map overview, panning", 0.3, 0.5, Over::Nothing),
    view("shop", 1.6, 0.0, Over::Shop),
    view("statistics", 1.6, 0.0, Over::Statistics),
    view("pause menu", 1.6, 0.0, Over::Pause),
];

/// The tile the camera looks at (the middle of `factory.py`'s factory).
pub const CENTER: [f32; 2] = [150.0, 170.0];

/// Processor time so far, by thread: (id, name, nanoseconds).
fn threads() -> Vec<(u64, String, u64)> {
    let mut out = Vec::new();
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return out;
    };
    for task in tasks.flatten() {
        let path = task.path();
        let read = |f: &str| std::fs::read_to_string(path.join(f)).unwrap_or_default();
        let Some(ns) = read("schedstat")
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
        else {
            continue;
        };
        let id = task.file_name().to_string_lossy().parse().unwrap_or(0);
        out.push((id, read("comm").trim().to_string(), ns));
    }
    out
}

/// Threads of a software graphics driver: the "graphics card" of a machine
/// without one.
fn is_software_gpu(name: &str) -> bool {
    name.starts_with("llvmpipe")
        || name.starts_with("lavapipe")
        || name.starts_with("vk:cmd")
        || name.starts_with("vk:queue")
}

#[derive(Debug)]
pub struct Meter {
    game: &'static str,
    settle: f64,
    measure: f64,
    only: Option<String>,
    index: usize,
    started: Instant,
    last: Instant,
    measuring: Option<Vec<(u64, String, u64)>>,
    /// When the measuring began, in seconds since 1970, to match a log of
    /// the graphics card's load.
    began: f64,
    times: Vec<f64>,
}

impl Meter {
    /// Seconds from `RACE_SETTLE` (2) and `RACE_MEASURE` (5); `RACE_ONLY`
    /// runs just the views whose names contain it.
    pub fn new(game: &'static str) -> Meter {
        let env = |name: &str, default: f64| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        let mut meter = Meter {
            game,
            settle: env("RACE_SETTLE", 2.0),
            measure: env("RACE_MEASURE", 5.0),
            only: std::env::var("RACE_ONLY").ok(),
            index: 0,
            started: Instant::now(),
            last: Instant::now(),
            measuring: None,
            began: 0.0,
            times: Vec::with_capacity(1 << 16),
        };
        meter.skip();
        meter
    }

    fn skip(&mut self) {
        while let (Some(v), Some(only)) = (VIEWS.get(self.index), &self.only)
            && !v.name.contains(only.as_str())
        {
            self.index += 1;
        }
    }

    /// Call once a frame, at the same point of it. Returns the view to show
    /// and the camera's center in tiles, or `None` when the race is over.
    /// `size` is the window's in logical pixels, `pixels` in real ones.
    pub fn frame(&mut self, size: [f32; 2], pixels: [u32; 2]) -> Option<(View, [f32; 2])> {
        let now = Instant::now();
        if self.measuring.is_some() {
            self.times.push((now - self.last).as_secs_f64() * 1000.0);
        }
        self.last = now;
        let elapsed = (now - self.started).as_secs_f64();
        if self.measuring.is_none() && elapsed >= self.settle {
            self.times.clear();
            self.measuring = Some(threads());
            self.began = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            self.last = Instant::now();
        } else if elapsed >= self.settle + self.measure
            && let Some(before) = self.measuring.take()
        {
            self.report(&before, pixels);
            self.index += 1;
            self.skip();
            self.started = Instant::now();
        }
        let view = *VIEWS.get(self.index)?;
        let t = self.started.elapsed().as_secs_f64();
        let width = size[0] / (32.0 * view.zoom);
        let shift = (t * std::f64::consts::TAU / 6.0).sin() as f32 * view.swing * width;
        Some((view, [CENTER[0] + shift, CENTER[1] + shift * 0.3]))
    }

    fn report(&mut self, before: &[(u64, String, u64)], pixels: [u32; 2]) {
        let view = VIEWS[self.index];
        let frames = self.times.len().max(1) as f64;
        let total: f64 = self.times.iter().sum();
        self.times.sort_by(f64::total_cmp);
        let at = |q: f64| self.times[((frames - 1.0) * q) as usize];
        let old: BTreeMap<u64, u64> = before.iter().map(|(id, _, ns)| (*id, *ns)).collect();
        let main = u64::from(std::process::id());
        let (mut cpu, mut main_cpu, mut gpu) = (0.0, 0.0, 0.0);
        let mut by_name: BTreeMap<String, f64> = BTreeMap::new();
        for (id, name, ns) in threads() {
            let ms = (ns - old.get(&id).copied().unwrap_or(0).min(ns)) as f64 / 1e6 / frames;
            if is_software_gpu(&name) {
                gpu += ms;
            } else {
                cpu += ms;
                if id == main {
                    main_cpu = ms;
                }
            }
            *by_name.entry(name).or_default() += ms;
        }
        // One line a view, read back by `table.py`: the game, the view, the
        // window, the frames; mean, median, 99th percentile and longest
        // frame; processor time a frame in all threads, in the main one and
        // in a software graphics driver's (ms); start and length (s).
        println!(
            "@race|{}|{}|{}x{}|{}|{:.4}|{:.4}|{:.4}|{:.4}|{cpu:.4}|{main_cpu:.4}|{gpu:.4}|{:.2}|{:.2}",
            self.game,
            view.name,
            pixels[0],
            pixels[1],
            self.times.len(),
            total / frames,
            at(0.5),
            at(0.99),
            at(1.0),
            self.began,
            total / 1000.0,
        );
        if std::env::var_os("RACE_THREADS").is_some() {
            let mut names: Vec<_> = by_name.into_iter().filter(|(_, ms)| *ms > 0.005).collect();
            names.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (name, ms) in names {
                println!("    {name}: {ms:.3} ms");
            }
        }
    }
}
