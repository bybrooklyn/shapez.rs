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
//! downmixes the effects to mono; this plays the raw files with the same
//! gains.

use std::cell::RefCell;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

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
/// next to the program, then the submodule the program was built from.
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
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../upstream/shapez-community-edition/res_raw/sounds/music"),
    );
    dirs.iter()
        .flat_map(|d| ["mp3", "ogg", "wav"].map(|ext| d.join(format!("{}.{ext}", music.file()))))
        .find(|p| p.is_file())
}

/// A decoded effect: mono samples at their own rate.
struct Effect {
    rate: u32,
    samples: Vec<f32>,
}

/// Decodes a WAV file to mono (`audioChannels(1)`: the channels averaged).
fn decode_mono(bytes: &[u8]) -> Option<Effect> {
    use rodio::Source;
    let decoder = rodio::Decoder::new(std::io::Cursor::new(bytes.to_vec())).ok()?;
    let channels = decoder.channels().max(1) as usize;
    let rate = decoder.sample_rate();
    let all: Vec<f32> = decoder.collect();
    let samples = all
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    Some(Effect { rate, samples })
}

/// The audio device and what plays on it.
pub struct Audio {
    stream: Option<rodio::OutputStream>,
    effects: Vec<(Sound, Effect)>,
    music: Option<(Music, rodio::Sink)>,
    /// `currentMusic`, even while no file or device plays it.
    current: Option<Music>,
    sound_volume: f32,
    music_volume: f32,
    /// `pageIsVisible`.
    visible: bool,
}

/// `volume=0.2` and `volume=0.15` from `gulp/sounds.js`.
const EFFECT_GAIN: f32 = 0.2;
const MUSIC_GAIN: f32 = 0.15;

impl Audio {
    /// Opens the default output device (none: everything stays silent)
    /// and decodes the effects.
    pub fn new(resources: &Resources) -> Audio {
        let stream = match rodio::OutputStreamBuilder::open_default_stream() {
            Ok(mut s) => {
                s.log_on_drop(false);
                Some(s)
            }
            Err(e) => {
                eprintln!("shapez: no sound: {e}");
                None
            }
        };
        let effects = if stream.is_some() {
            Sound::ALL
                .iter()
                .filter_map(|&s| {
                    let bytes = resources.read(&format!("res_raw/sounds/sfx/{}.wav", s.file()))?;
                    Some((s, decode_mono(&bytes)?))
                })
                .collect()
        } else {
            Vec::new()
        };
        Audio {
            stream,
            effects,
            music: None,
            current: None,
            sound_volume: 1.0,
            music_volume: 1.0,
            visible: true,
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
        }
    }

    /// Plays the sounds asked for since the last frame.
    pub fn flush(&mut self) {
        let sounds = take();
        let Some(stream) = &self.stream else {
            return;
        };
        for sound in sounds {
            let Some((_, effect)) = self.effects.iter().find(|(s, _)| *s == sound) else {
                continue;
            };
            use rodio::Source;
            let source = rodio::buffer::SamplesBuffer::new(1, effect.rate, effect.samples.clone())
                .amplify(self.sound_volume * EFFECT_GAIN);
            stream.mixer().add(source);
        }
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
        let (Some(stream), Some(music)) = (&self.stream, music) else {
            return;
        };
        let Some(path) = music_path(music) else {
            return;
        };
        let Ok(file) = File::open(&path) else {
            return;
        };
        let Ok(source) = rodio::Decoder::new_looped(BufReader::new(file)) else {
            eprintln!("shapez: could not play {}", path.display());
            return;
        };
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.set_volume(self.music_volume * MUSIC_GAIN);
        sink.append(source);
        if !self.visible {
            sink.pause();
        }
        self.music = Some((music, sink));
    }

    /// `onPageRenderableStateChanged`: the music pauses while the window
    /// can't be seen.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if let Some((_, sink)) = &self.music {
            if visible {
                sink.play();
            } else {
                sink.pause();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let effect = decode_mono(&bytes).expect("decodes");
            assert!(effect.samples.len() > 1000, "{}", s.file());
        }
    }
}
