//! Sound (`platform/sound.js`, `game/sound_proxy.js`): the UI sounds and
//! the theme music.
//!
//! Anything in the game asks for a sound with [`play`] (`app.sound
//! .playUiSound`) or [`play_ui`] (`root.soundProxy.playUi`, which drops a
//! sound while more than five started in the last 0.1 s). The requests
//! wait in a per-thread queue that the window's [`Audio`] plays each
//! frame; tests read it with [`take`].
//!
//! Upstream's build bakes its levels into the encoded files (the effects
//! at `volume=0.2`, the music at `volume=0.15`, `gulp/sounds.js`) and
//! encodes the effects as mono 22050 Hz mp3. This plays the raw files
//! with the same gains, and turns each effect into mono at the device's
//! rate once, through a band-limited filter that keeps what the 22050 Hz
//! encode keeps. (rodio's own mixer resamples linearly with no filter: the
//! 96 kHz effects folded back into harsh, clicky noise.) The effects and
//! the music load on their own threads so nothing stalls a frame.
//!
//! The browser build has no threads: its effects are prepared a few at a
//! time between frames, and its music plays through the page's own audio
//! element (as CE's Howler does with `html5: true`), streamed from the
//! `music` folder next to the page, so the 116 MB of mp3 is neither built
//! in nor decoded in memory. Browsers start sound only after the first
//! key, click or touch, which is when the window makes its [`Audio`].

use std::borrow::Cow;
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};

use shapez_render::resources::Resources;

/// `SOUNDS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sound {
    UiClick,
    UiError,
    DialogError,
    DialogOk,
    SwishHide,
    SwishShow,
    BadgeNotification,
    LevelComplete,
    DestroyBuilding,
    PlaceBuilding,
    PlaceBelt,
    Copy,
    UnlockUpgrade,
    TutorialStep,
}

impl Sound {
    pub const ALL: [Sound; 14] = [
        Sound::UiClick,
        Sound::UiError,
        Sound::DialogError,
        Sound::DialogOk,
        Sound::SwishHide,
        Sound::SwishShow,
        Sound::BadgeNotification,
        Sound::LevelComplete,
        Sound::DestroyBuilding,
        Sound::PlaceBuilding,
        Sound::PlaceBelt,
        Sound::Copy,
        Sound::UnlockUpgrade,
        Sound::TutorialStep,
    ];

    /// The file name in `res_raw/sounds/sfx`.
    pub fn file(self) -> &'static str {
        match self {
            Sound::UiClick => "ui_click",
            Sound::UiError => "ui_error",
            Sound::DialogError => "dialog_error",
            Sound::DialogOk => "dialog_ok",
            Sound::SwishHide => "ui_swish_hide",
            Sound::SwishShow => "ui_swish_show",
            Sound::BadgeNotification => "badge_notification",
            Sound::LevelComplete => "level_complete",
            Sound::DestroyBuilding => "destroy_building",
            Sound::PlaceBuilding => "place_building",
            Sound::PlaceBelt => "place_belt",
            Sound::Copy => "copy",
            Sound::UnlockUpgrade => "unlock_upgrade",
            Sound::TutorialStep => "tutorial_step",
        }
    }

    /// Its file among CE's resources.
    pub fn path(self) -> String {
        format!("res_raw/sounds/sfx/{}.wav", self.file())
    }
}

/// `MUSIC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Music {
    Menu,
    Theme,
    Puzzle,
}

impl Music {
    /// The file name in `res_raw/sounds/music`.
    pub fn file(self) -> &'static str {
        match self {
            Music::Menu => "menu",
            Music::Theme => "theme-full",
            Music::Puzzle => "puzzle-full",
        }
    }
}

/// `avgSoundDurationSeconds`, `maxOngoingUiSounds`.
const AVG_SOUND_DURATION: f64 = 0.1;
const MAX_ONGOING_UI_SOUNDS: usize = 5;
/// Requests kept when nothing plays them (a headless run).
const QUEUE_LIMIT: usize = 64;

thread_local! {
    static QUEUE: RefCell<Vec<Sound>> = const { RefCell::new(Vec::new()) };
    /// `SoundProxy.playingUiSounds`: when the recent ones started.
    static PLAYING: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    /// `root.time.realtimeNow()`, set by the game each frame.
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Sets the game's real time (`time.updateRealtimeNow`), which
/// [`play_ui`] measures with.
pub fn set_clock(now: f64) {
    CLOCK.set(now);
    // A clock that went back is another game's: its sounds are gone.
    PLAYING.with_borrow_mut(|playing| playing.retain(|&t| t <= now));
}

/// `app.sound.playUiSound(key)`.
pub fn play(sound: Sound) {
    QUEUE.with_borrow_mut(|q| {
        if q.len() < QUEUE_LIMIT {
            q.push(sound);
        }
    });
}

/// `root.soundProxy.playUi(id)` (also `playUiClick` and `playUiError`):
/// skipped while more than five sounds started in the last 0.1 s of the
/// game's real time.
pub fn play_ui(sound: Sound) {
    let now = CLOCK.get();
    let allowed = PLAYING.with_borrow_mut(|playing| {
        playing.retain(|t| now - t <= AVG_SOUND_DURATION);
        if playing.len() > MAX_ONGOING_UI_SOUNDS {
            return false;
        }
        playing.push(now);
        true
    });
    if allowed {
        play(sound);
    }
}

/// The sounds asked for since the last call.
pub fn take() -> Vec<Sound> {
    QUEUE.with_borrow_mut(std::mem::take)
}

/// Where the music files may be: `$SHAPEZ_UPSTREAM`'s, a `music` folder
/// next to the program, then the repository's copy
/// (`crates/render/assets/res_raw/sounds/music`, CE's music as its desktop
/// build ships it). The music (116 MB) isn't built into the program, so a
/// copy of it moved elsewhere needs the `music` folder next to it.
#[cfg(not(target_arch = "wasm32"))]
fn music_path(music: Music) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("SHAPEZ_UPSTREAM") {
        dirs.push(PathBuf::from(dir).join("res_raw/sounds/music"));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
    {
        dirs.push(dir.join("music"));
    }
    dirs.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../render/assets/res_raw/sounds/music"),
    );
    dirs.iter()
        .flat_map(|d| ["mp3", "ogg", "wav"].map(|ext| d.join(format!("{}.{ext}", music.file()))))
        .find(|p| p.is_file())
}

/// Reads a file through and drops what it read, so the system has it
/// cached for the reads that follow.
#[cfg(not(target_arch = "wasm32"))]
fn warm_page_cache(path: &std::path::Path) -> std::io::Result<()> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    while file.read(&mut buf)? > 0 {}
    Ok(())
}

/// A decoded effect: mono samples at their own rate.
struct Effect {
    rate: u32,
    samples: Vec<f32>,
}

/// Decodes a WAV file to mono (`audioChannels(1)`: the channels averaged).
fn decode_mono(bytes: Cow<'static, [u8]>) -> Option<Effect> {
    use rodio::Source;
    let decoder = rodio::Decoder::new(std::io::Cursor::new(bytes)).ok()?;
    let channels = decoder.channels().max(1) as usize;
    let rate = decoder.sample_rate();
    let all: Vec<f32> = decoder.collect();
    // ffmpeg's `-ac 1` (upstream's encode): a stereo pair is summed at
    // -3 dB each, not averaged, so stereo effects are that much louder.
    let gain = if channels == 2 {
        std::f32::consts::FRAC_1_SQRT_2
    } else {
        1.0 / channels as f32
    };
    let samples = all
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() * gain)
        .collect();
    Some(Effect { rate, samples })
}

/// The highest frequency upstream's effects keep: they're encoded at
/// 22050 Hz, and LAME's low-pass sits a little under that rate's Nyquist.
const EFFECT_CUTOFF_HZ: f32 = 10_500.0;
/// The filter's half-length, in zero crossings of its sinc.
const SINC_ZEROS: f64 = 16.0;
/// Fractional positions the filter is tabulated at.
const SINC_PHASES: usize = 1024;
/// Fade at each end of an effect, so a file that starts or stops away
/// from zero doesn't click.
const EDGE_FADE_SECONDS: f64 = 0.0015;

/// Resamples mono `samples` from `from` Hz to `to` Hz through a
/// Blackman-windowed sinc low-pass at `cutoff` Hz (clamped below both
/// rates' Nyquist).
fn resample(samples: &[f32], from: u32, to: u32, cutoff: f32) -> Vec<f32> {
    if samples.is_empty() || from == 0 || to == 0 {
        return Vec::new();
    }
    let nyquist = 0.5 * from.min(to) as f64;
    let cutoff = (cutoff as f64).min(0.9 * nyquist);
    // The cutoff in cycles per input sample, and the filter's half-length
    // in input samples.
    let fc = cutoff / from as f64;
    let half = (SINC_ZEROS / (2.0 * fc)).ceil() as i64;
    let taps = (2 * half) as usize;
    // table[phase][j]: the tap for input k = floor(t) - half + 1 + j when
    // t's fraction is phase / SINC_PHASES.
    let mut table = vec![0f32; (SINC_PHASES + 1) * taps];
    for phase in 0..=SINC_PHASES {
        let frac = phase as f64 / SINC_PHASES as f64;
        let row = &mut table[phase * taps..(phase + 1) * taps];
        let mut sum = 0.0;
        for (j, tap) in row.iter_mut().enumerate() {
            let d = frac + (half - 1 - j as i64) as f64;
            let x = d / half as f64;
            let h = if x.abs() >= 1.0 {
                0.0
            } else {
                let w = 0.42
                    + 0.5 * (std::f64::consts::PI * x).cos()
                    + 0.08 * (2.0 * std::f64::consts::PI * x).cos();
                let a = 2.0 * fc * d;
                let sinc = if a.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * a).sin() / (std::f64::consts::PI * a)
                };
                2.0 * fc * sinc * w
            };
            *tap = h as f32;
            sum += h;
        }
        // Unity gain at DC for every phase.
        for tap in row.iter_mut() {
            *tap = (*tap as f64 / sum) as f32;
        }
    }
    let step = from as f64 / to as f64;
    let len = ((samples.len() as f64) / step).ceil() as usize;
    let mut out = Vec::with_capacity(len);
    for n in 0..len {
        let t = n as f64 * step;
        let base = t.floor();
        let phase = ((t - base) * SINC_PHASES as f64).round() as usize;
        let row = &table[phase * taps..(phase + 1) * taps];
        let first = base as i64 - half + 1;
        let mut acc = 0f32;
        for (j, tap) in row.iter().enumerate() {
            let k = first + j as i64;
            if k >= 0 && (k as usize) < samples.len() {
                acc += samples[k as usize] * tap;
            }
        }
        out.push(acc);
    }
    out
}

/// Fades the first and last [`EDGE_FADE_SECONDS`] in and out.
fn fade_edges(samples: &mut [f32], rate: u32) {
    let n = ((rate as f64 * EDGE_FADE_SECONDS) as usize).min(samples.len() / 2);
    for i in 0..n {
        let g = 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
        samples[i] *= g;
        let last = samples.len() - 1 - i;
        samples[last] *= g;
    }
}

/// An effect ready for the device: mono at `rate`, filtered and faded.
fn prepare(bytes: Cow<'static, [u8]>, rate: u32) -> Option<Vec<f32>> {
    let effect = decode_mono(bytes)?;
    let mut samples = resample(&effect.samples, effect.rate, rate, EFFECT_CUTOFF_HZ);
    fade_edges(&mut samples, rate);
    Some(samples)
}

/// Opens the default output device with a fixed, roomy buffer (about
/// 20 ms) where the device takes one: the default can be so small that a
/// busy frame starves it into crackles. Falls back to rodio's defaults.
fn open_stream() -> Result<rodio::OutputStream, rodio::StreamError> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let fixed = || -> Option<rodio::OutputStream> {
        let device = rodio::cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        // About 45 ms in all, in four periods of about 11: a smaller
        // buffer crackled whenever the CPU was busy (opening a save, or a
        // software GPU driver using every core), and a UI sound 45 ms late
        // can't be told apart from one 20 ms late.
        let frames = (config.sample_rate().0 / 25).next_power_of_two();
        let frames = match config.buffer_size() {
            rodio::cpal::SupportedBufferSize::Range { min, max } => frames.clamp(*min, *max),
            rodio::cpal::SupportedBufferSize::Unknown => frames,
        };
        rodio::OutputStreamBuilder::from_device(device)
            .ok()?
            .with_buffer_size(rodio::cpal::BufferSize::Fixed(frames))
            .open_stream()
            .ok()
    };
    match fixed() {
        Some(stream) => Ok(stream),
        None => rodio::OutputStreamBuilder::open_default_stream(),
    }
}

/// Each effect's samples, ready for the device.
type Effects = Vec<(Sound, Vec<f32>)>;

/// A music file read and decoded off the main thread.
type MusicSource = rodio::decoder::LoopedDecoder<std::io::BufReader<std::fs::File>>;

/// The audio device and what plays on it.
pub struct Audio {
    stream: Option<rodio::OutputStream>,
    /// The effects at the device's rate, filled by a loader thread.
    effects: Arc<OnceLock<Effects>>,
    /// The device's sample rate.
    rate: u32,
    /// Sounds asked for while the effects were still loading (the press
    /// that opened the device is one), with when.
    waiting: Vec<(Sound, web_time::Instant)>,
    music: Option<(Music, rodio::Sink)>,
    /// A music file still loading.
    loading: Option<(Music, Receiver<Option<MusicSource>>)>,
    /// `currentMusic`, even while no file or device plays it.
    current: Option<Music>,
    sound_volume: f32,
    music_volume: f32,
    /// `pageIsVisible`.
    visible: bool,
    /// Effects still to prepare between frames, once their files have been
    /// fetched (the browser build).
    unprepared: Vec<Sound>,
    /// Effects prepared so far, until all are and they move to `effects`.
    prepared: Effects,
    resources: Resources,
    /// The page's audio element playing the music (the browser build).
    #[cfg(target_arch = "wasm32")]
    page_music: Option<web_sys::HtmlAudioElement>,
}

/// `volume=0.2` and `volume=0.15` from `gulp/sounds.js`.
const EFFECT_GAIN: f32 = 0.2;
const MUSIC_GAIN: f32 = 0.15;

impl Audio {
    /// Opens the default output device (none: everything stays silent)
    /// and decodes the effects.
    pub fn new(resources: &Resources) -> Audio {
        let stream = match open_stream() {
            Ok(mut s) => {
                s.log_on_drop(false);
                Some(s)
            }
            Err(e) => {
                eprintln!("shapez: no sound: {e}");
                None
            }
        };
        let effects = Arc::new(OnceLock::new());
        let rate = stream.as_ref().map_or(48_000, |s| s.config().sample_rate());
        let mut unprepared = Vec::new();
        if stream.is_some() {
            if cfg!(target_arch = "wasm32") {
                // No threads: `flush` prepares them a few at a time.
                unprepared = Sound::ALL.to_vec();
            } else {
                let resources = resources.clone();
                let slot = effects.clone();
                let spawned =
                    std::thread::Builder::new()
                        .name("shapez-sfx".into())
                        .spawn(move || {
                            let ready = Sound::ALL
                                .iter()
                                .filter_map(|&s| {
                                    let bytes = resources.read(&s.path())?;
                                    Some((s, prepare(bytes, rate)?))
                                })
                                .collect();
                            let _ = slot.set(ready);
                        });
                if spawned.is_err() {
                    eprintln!("shapez: no sound effects: could not start their loader");
                }
            }
        }
        Audio {
            stream,
            effects,
            rate,
            waiting: Vec::new(),
            music: None,
            loading: None,
            current: None,
            sound_volume: 1.0,
            music_volume: 1.0,
            visible: true,
            unprepared,
            prepared: Vec::new(),
            resources: resources.clone(),
            #[cfg(target_arch = "wasm32")]
            page_music: None,
        }
    }

    /// Prepares effects left to prepare whose files are here, for up to
    /// about 4 ms (the first one whatever it takes).
    fn prepare_some(&mut self) {
        if self.unprepared.is_empty() {
            return;
        }
        let start = web_time::Instant::now();
        let mut i = 0;
        while i < self.unprepared.len() {
            let path = self.unprepared[i].path();
            if Resources::is_on_its_way(&path) {
                i += 1;
                continue;
            }
            let sound = self.unprepared.remove(i);
            if let Some(samples) = self
                .resources
                .read(&path)
                .and_then(|bytes| prepare(bytes, self.rate))
            {
                self.prepared.push((sound, samples));
            }
            if start.elapsed() > std::time::Duration::from_millis(4) {
                break;
            }
        }
        if self.unprepared.is_empty() {
            let _ = self.effects.set(std::mem::take(&mut self.prepared));
        }
    }

    /// `setSoundVolume` / `setMusicVolume` (clamped to 0..1).
    pub fn set_volumes(&mut self, sound: f64, music: f64) {
        self.sound_volume = sound.clamp(0.0, 1.0) as f32;
        let music = music.clamp(0.0, 1.0) as f32;
        if music != self.music_volume {
            self.music_volume = music;
            if let Some((_, sink)) = &self.music {
                sink.set_volume(music * MUSIC_GAIN);
            }
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = &self.page_music {
                el.set_volume((music * MUSIC_GAIN) as f64);
            }
        }
    }

    /// Plays the sounds asked for since the last frame, and starts music
    /// that finished loading.
    pub fn flush(&mut self) {
        let sounds = take();
        self.prepare_some();
        self.start_loaded_music();
        let Some(stream) = &self.stream else {
            return;
        };
        let now = web_time::Instant::now();
        if self.effects.get().is_none() && self.prepared.is_empty() {
            self.waiting.extend(sounds.into_iter().map(|s| (s, now)));
            return;
        }
        let effects = self.effects.get().unwrap_or(&self.prepared);
        // Sounds that waited on the loader still play if it was quick; a
        // late click would only confuse.
        let late = std::time::Duration::from_millis(250);
        let waited = std::mem::take(&mut self.waiting)
            .into_iter()
            .filter(|(_, at)| now.duration_since(*at) < late);
        for (sound, at) in waited.chain(sounds.into_iter().map(|s| (s, now))) {
            let Some((_, samples)) = effects.iter().find(|(s, _)| *s == sound) else {
                if self.unprepared.contains(&sound) {
                    self.waiting.push((sound, at));
                }
                continue;
            };
            use rodio::Source;
            let source = rodio::buffer::SamplesBuffer::new(1, self.rate, samples.clone())
                .amplify(self.sound_volume * EFFECT_GAIN);
            stream.mixer().add(source);
        }
    }

    /// Plays the music the loader thread finished, if it's still wanted.
    fn start_loaded_music(&mut self) {
        let Some((music, rx)) = &self.loading else {
            return;
        };
        let music = *music;
        let source = match rx.try_recv() {
            Ok(source) => source,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.loading = None;
        let (Some(stream), Some(source)) = (&self.stream, source) else {
            return;
        };
        if self.current != Some(music) {
            return;
        }
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.set_volume(self.music_volume * MUSIC_GAIN);
        sink.append(source);
        if !self.visible {
            sink.pause();
        }
        self.music = Some((music, sink));
    }

    /// `playThemeMusic(key)`: switches only when the music changes.
    pub fn play_music(&mut self, music: Option<Music>) {
        if music == self.current {
            return;
        }
        self.current = music;
        if let Some((_, sink)) = self.music.take() {
            sink.stop();
        }
        self.loading = None;
        #[cfg(target_arch = "wasm32")]
        self.play_page_music(music);
        #[cfg(not(target_arch = "wasm32"))]
        self.play_file_music(music);
    }

    /// Starts loading a piece from its file, to play once it's ready.
    #[cfg(not(target_arch = "wasm32"))]
    fn play_file_music(&mut self, music: Option<Music>) {
        let (Some(_), Some(music)) = (&self.stream, music) else {
            return;
        };
        let Some(path) = music_path(music) else {
            return;
        };
        // Probing the mp3 would stall the frame, so it happens here. The
        // file is read through once first, so the audio thread's reads come
        // from the page cache and never wait on the disk; it is then
        // streamed rather than held (the theme alone is 79 MB).
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("shapez-music".into())
            .spawn(move || {
                let source = warm_page_cache(&path)
                    .and_then(|()| std::fs::File::open(&path))
                    .ok()
                    .and_then(|file| {
                        rodio::Decoder::new_looped(std::io::BufReader::with_capacity(1 << 16, file))
                            .ok()
                    });
                if source.is_none() {
                    eprintln!("shapez: could not play {}", path.display());
                }
                let _ = tx.send(source);
            });
        if spawned.is_ok() {
            self.loading = Some((music, rx));
        }
    }

    /// `onPageRenderableStateChanged`: the music pauses while the window
    /// can't be seen.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = &self.page_music {
            if visible {
                start_page_music(el);
            } else {
                let _ = el.pause();
            }
        }
        if let Some((_, sink)) = &self.music {
            if visible {
                sink.play();
            } else {
                sink.pause();
            }
        }
    }

    /// The browser build's `playThemeMusic`: a new audio element for the
    /// piece (the old one stopped and let go), looping at the music volume.
    #[cfg(target_arch = "wasm32")]
    fn play_page_music(&mut self, music: Option<Music>) {
        if let Some(old) = self.page_music.take() {
            let _ = old.pause();
            old.remove_attribute("src").ok();
            old.load();
        }
        let Some(music) = music else { return };
        let Ok(el) = web_sys::HtmlAudioElement::new_with_src(&page_music_url(music)) else {
            return;
        };
        el.set_loop(true);
        el.set_preload("auto");
        el.set_volume((self.music_volume * MUSIC_GAIN) as f64);
        if self.visible {
            start_page_music(&el);
        }
        self.page_music = Some(el);
    }
}

/// Where the browser build finds a piece: `music/NAME.mp3` next to the
/// page (`tools/web/build.sh` copies the folder there).
#[cfg(any(target_arch = "wasm32", test))]
fn page_music_url(music: Music) -> String {
    format!("music/{}.mp3", music.file())
}

/// Starts (or resumes) an audio element, logging why if the browser won't.
#[cfg(target_arch = "wasm32")]
fn start_page_music(el: &web_sys::HtmlAudioElement) {
    let Ok(promise) = el.play() else { return };
    let src = el.src();
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = wasm_bindgen_futures::JsFuture::from(promise).await {
            // Replaced or paused before it started is no failure.
            let name = js_sys::Reflect::get(&e, &"name".into())
                .ok()
                .and_then(|n| n.as_string())
                .unwrap_or_default();
            if name != "AbortError" {
                web_sys::console::warn_3(&"shapez.rs: could not play".into(), &src.into(), &e);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tools/web/build.sh` copies the repository's music folder next to
    /// the page as `music`; the browser build asks for these names in it.
    #[test]
    fn the_browser_build_asks_for_music_the_repository_has() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../render/assets/res_raw/sounds");
        for music in [Music::Menu, Music::Theme, Music::Puzzle] {
            let url = page_music_url(music);
            assert!(dir.join(&url).is_file(), "{url}");
        }
        let script = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/web/build.sh"
        ))
        .unwrap();
        assert!(
            script.contains("res_raw/sounds/music"),
            "build.sh copies the music"
        );
    }

    #[test]
    fn the_repository_has_every_piece_of_music() {
        for music in [Music::Menu, Music::Theme, Music::Puzzle] {
            let path = music_path(music).expect("found");
            let file = std::fs::File::open(&path).unwrap();
            // As the game opens it: streamed from the file.
            let decoder =
                rodio::Decoder::new_looped(std::io::BufReader::new(file)).expect("decodes");
            use rodio::Source;
            assert_eq!((decoder.sample_rate(), decoder.channels()), (44100, 2));
            assert!(decoder.take(44100).count() == 44100);
        }
    }

    #[test]
    fn stereo_effects_mix_down_as_ffmpeg_does() {
        // `ffmpeg -i tutorial_step.wav -ac 1` peaks at 0.677 (upstream's
        // encode); averaging the channels gave 0.478.
        let bytes = Resources::Embedded
            .read("res_raw/sounds/sfx/tutorial_step.wav")
            .unwrap();
        let effect = decode_mono(bytes.clone()).unwrap();
        let peak = effect.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.677).abs() < 0.002, "{peak}");
    }

    #[test]
    fn the_proxy_drops_sounds_while_more_than_five_play() {
        take();
        set_clock(10.0);
        for _ in 0..8 {
            play_ui(Sound::UiClick);
        }
        // The sixth still plays (`length > 5`), then none.
        assert_eq!(take().len(), 6);
        set_clock(10.2);
        play_ui(Sound::UiClick);
        assert_eq!(take(), vec![Sound::UiClick]);
    }

    #[test]
    fn every_effect_is_built_in_and_decodes() {
        let res = Resources::Embedded;
        for s in Sound::ALL {
            let bytes = res
                .read(&format!("res_raw/sounds/sfx/{}.wav", s.file()))
                .unwrap_or_else(|| panic!("{} built in", s.file()));
            let effect = decode_mono(bytes.clone()).expect("decodes");
            assert!(effect.samples.len() > 1000, "{}", s.file());
        }
    }

    fn sine(freq: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        // The middle half, away from the edges.
        let x = &x[x.len() / 4..x.len() * 3 / 4];
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn resampling_keeps_what_upstreams_encode_keeps_and_drops_the_rest() {
        for to in [44_100, 48_000] {
            // A 1 kHz tone survives at full level and the right length.
            let low = resample(&sine(1000.0, 96_000, 0.2), 96_000, to, EFFECT_CUTOFF_HZ);
            assert!((low.len() as f64 - to as f64 * 0.2).abs() <= 1.0);
            assert!(
                (rms(&low) - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
                "{}",
                rms(&low)
            );
            // A 30 kHz tone (above what a 22050 Hz mp3 holds, and what a
            // linear resampler folds back down into the audible range) is
            // gone, as is a 16 kHz one.
            for freq in [16_000.0, 30_000.0] {
                let high = resample(&sine(freq, 96_000, 0.2), 96_000, to, EFFECT_CUTOFF_HZ);
                assert!(rms(&high) < 0.003, "{freq} Hz to {to}: {}", rms(&high));
            }
        }
    }

    #[test]
    fn prepared_effects_fade_in_and_out() {
        let res = Resources::Embedded;
        for s in Sound::ALL {
            let bytes = res
                .read(&format!("res_raw/sounds/sfx/{}.wav", s.file()))
                .unwrap();
            let samples = prepare(bytes.clone(), 48_000).unwrap();
            assert_eq!(samples[0], 0.0, "{}", s.file());
            assert!(samples.last().unwrap().abs() < 1e-6, "{}", s.file());
            let effect = decode_mono(bytes.clone()).unwrap();
            let seconds = effect.samples.len() as f64 / effect.rate as f64;
            assert!(
                (samples.len() as f64 / 48_000.0 - seconds).abs() < 0.001,
                "{}",
                s.file()
            );
        }
    }
}
