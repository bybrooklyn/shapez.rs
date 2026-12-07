//! The application settings (`profile/application_settings.js`): what the
//! settings screen edits, kept in `app_settings.bin` next to the savegames,
//! in upstream's format (`{ version, settings }` through the same storage
//! as savegames), so shapez.rs and shapez CE can share a folder.
//!
//! Each setting has an id, a kind (on/off, one of a list, or a number from
//! 0 to 1) and a default, in `SettingsStorage`'s order. Older files migrate
//! as upstream's `migrate` does; files from a newer version, or with a
//! value upstream's `validate` rejects, are refused and the defaults used.

use crate::fs;
use std::path::Path;

use shapez_sim::save::{Object, Value};

use crate::file::{FileError, pack, unpack};
use crate::store::write_atomically;

/// `getCurrentVersion()`.
pub const SETTINGS_VERSION: u64 = 32;

/// The file's name in the savegame folder.
pub const SETTINGS_FILE: &str = "app_settings.bin";

/// The language codes in `LANGUAGES`, in its order.
pub const LANGUAGES: [&str; 26] = [
    "en", "zh-CN", "zh-TW", "ja", "kor", "cs", "da", "de", "es-419", "fr", "it", "hu", "nl", "no",
    "pl", "pt-PT", "pt-BR", "ro", "ru", "fi", "sv", "tr", "uk", "he", "ar", "bg",
];

/// `uiScales`: id and size.
pub const UI_SCALES: [(&str, f64); 5] = [
    ("super_small", 0.6),
    ("small", 0.8),
    ("regular", 1.0),
    ("large", 1.05),
    ("huge", 1.1),
];

/// `scrollWheelSensitivities`: id and scale.
pub const SCROLL_WHEEL_SENSITIVITIES: [(&str, f64); 5] = [
    ("super_slow", 0.25),
    ("slow", 0.5),
    ("regular", 1.0),
    ("fast", 2.0),
    ("super_fast", 4.0),
];

/// `movementSpeeds`: id and multiplier.
pub const MOVEMENT_SPEEDS: [(&str, f64); 6] = [
    ("super_slow", 0.25),
    ("slow", 0.5),
    ("regular", 1.0),
    ("fast", 2.0),
    ("super_fast", 4.0),
    ("extremely_fast", 8.0),
];

/// `autosaveIntervals`: id and seconds (`None`: disabled).
pub const AUTOSAVE_INTERVALS: [(&str, Option<f64>); 6] = [
    ("one_minute", Some(60.0)),
    ("two_minutes", Some(120.0)),
    ("five_minutes", Some(300.0)),
    ("ten_minutes", Some(600.0)),
    ("twenty_minutes", Some(1200.0)),
    ("disabled", None),
];

/// `refreshRateOptions` (a release build's).
pub const REFRESH_RATES: [&str; 5] = ["30", "60", "120", "180", "240"];

/// `THEMES`.
pub const THEMES: [&str; 2] = ["dark", "light"];

/// A setting's value.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    /// One of the setting's options, by id.
    Enum(String),
    /// A number from 0 to 1.
    Range(f64),
}

impl SettingValue {
    fn to_value(&self) -> Value {
        match self {
            SettingValue::Bool(b) => Value::Bool(*b),
            SettingValue::Enum(s) => Value::from(s.as_str()),
            SettingValue::Range(n) => Value::from(*n),
        }
    }
}

/// `SettingsStorage`'s fields and their defaults, in its order.
fn defaults() -> Vec<(&'static str, SettingValue)> {
    use SettingValue::{Bool, Enum, Range};
    let e = |s: &str| Enum(s.to_string());
    vec![
        ("uiScale", e("regular")),
        ("fullscreen", Bool(true)),
        ("soundVolume", Range(1.0)),
        ("musicVolume", Range(1.0)),
        ("theme", e("light")),
        ("refreshRate", e("60")),
        ("scrollWheelSensitivity", e("regular")),
        ("movementSpeed", e("regular")),
        ("language", e("auto-detect")),
        ("autosaveInterval", e("two_minutes")),
        ("alwaysMultiplace", Bool(false)),
        ("shapeTooltipAlwaysOn", Bool(false)),
        ("offerHints", Bool(true)),
        ("enableTunnelSmartplace", Bool(true)),
        ("vignette", Bool(true)),
        ("compactBuildingInfo", Bool(false)),
        ("disableCutDeleteWarnings", Bool(false)),
        ("rotationByBuilding", Bool(true)),
        ("clearCursorOnDeleteWhilePlacing", Bool(true)),
        ("displayChunkBorders", Bool(false)),
        ("pickMinerOnPatch", Bool(true)),
        ("enableMousePan", Bool(true)),
        ("enableColorBlindHelper", Bool(false)),
        ("lowQualityMapResources", Bool(false)),
        ("disableTileGrid", Bool(false)),
        ("lowQualityTextures", Bool(false)),
        ("simplifiedBelts", Bool(false)),
        ("zoomToCursor", Bool(true)),
        ("mapResourcesScale", Range(0.5)),
    ]
}

/// The option ids an enum setting accepts (`validate`), or `None` for a
/// setting that isn't an enum.
pub fn enum_options(id: &str) -> Option<Vec<&'static str>> {
    Some(match id {
        "language" => LANGUAGES.to_vec(),
        "uiScale" => UI_SCALES.iter().map(|s| s.0).collect(),
        "theme" => THEMES.to_vec(),
        "autosaveInterval" => AUTOSAVE_INTERVALS.iter().map(|s| s.0).collect(),
        "scrollWheelSensitivity" => SCROLL_WHEEL_SENSITIVITIES.iter().map(|s| s.0).collect(),
        "movementSpeed" => MOVEMENT_SPEEDS.iter().map(|s| s.0).collect(),
        "refreshRate" => REFRESH_RATES.to_vec(),
        _ => return None,
    })
}

/// `migrate`: each version's step sets what it added (or reset) to this.
fn migrations() -> Vec<(u64, &'static str, SettingValue)> {
    use SettingValue::{Bool, Enum, Range};
    let e = |s: &str| Enum(s.to_string());
    vec![
        (6, "alwaysMultiplace", Bool(false)),
        (7, "offerHints", Bool(true)),
        (8, "scrollWheelSensitivity", e("regular")),
        (9, "language", e("auto-detect")),
        (10, "movementSpeed", e("regular")),
        (11, "enableTunnelSmartplace", Bool(true)),
        (12, "vignette", Bool(true)),
        (13, "compactBuildingInfo", Bool(false)),
        (14, "disableCutDeleteWarnings", Bool(false)),
        (15, "autosaveInterval", e("two_minutes")),
        (16, "enableTunnelSmartplace", Bool(true)),
        (17, "enableColorBlindHelper", Bool(false)),
        (18, "rotationByBuilding", Bool(true)),
        (19, "lowQualityMapResources", Bool(false)),
        (20, "disableTileGrid", Bool(false)),
        (21, "lowQualityTextures", Bool(false)),
        (22, "clearCursorOnDeleteWhilePlacing", Bool(true)),
        (23, "displayChunkBorders", Bool(false)),
        (24, "refreshRate", e("60")),
        (25, "musicVolume", Range(0.5)),
        (25, "soundVolume", Range(0.5)),
        (26, "pickMinerOnPatch", Bool(true)),
        (27, "simplifiedBelts", Bool(false)),
        (28, "enableMousePan", Bool(true)),
        (29, "zoomToCursor", Bool(true)),
        (30, "mapResourcesScale", Range(0.5)),
        (30, "offerHints", Bool(true)),
        (31, "shapeTooltipAlwaysOn", Bool(false)),
    ]
}

/// The settings, in the order the file keeps them.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSettings {
    values: Vec<(String, SettingValue)>,
    /// `keybindingOverrides`: keybinding id to key code.
    pub keybinding_overrides: Vec<(String, f64)>,
    /// Keys upstream keeps that shapez.rs doesn't know (from mods or other
    /// versions), written back as they were.
    extra: Vec<(String, Value)>,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            values: defaults()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            keybinding_overrides: Vec::new(),
            extra: Vec::new(),
        }
    }
}

impl AppSettings {
    /// A setting's value, if it is one.
    pub fn get(&self, id: &str) -> Option<&SettingValue> {
        self.values.iter().find(|(k, _)| k == id).map(|(_, v)| v)
    }

    pub fn bool(&self, id: &str) -> bool {
        matches!(self.get(id), Some(SettingValue::Bool(true)))
    }

    /// An enum setting's option id (empty for an unknown setting).
    pub fn enum_id(&self, id: &str) -> &str {
        match self.get(id) {
            Some(SettingValue::Enum(s)) => s,
            _ => "",
        }
    }

    pub fn range(&self, id: &str) -> f64 {
        match self.get(id) {
            Some(SettingValue::Range(n)) => *n,
            _ => 0.0,
        }
    }

    /// `updateSetting`: sets a value, if the setting takes it.
    pub fn set(&mut self, id: &str, value: SettingValue) -> bool {
        if !validate(id, &value) {
            return false;
        }
        match self.values.iter_mut().find(|(k, _)| k == id) {
            Some(slot) => slot.1 = value,
            None => return false,
        }
        true
    }

    /// `getInterfaceScaleValue()`.
    pub fn ui_scale(&self) -> f64 {
        lookup(&UI_SCALES, self.enum_id("uiScale")).unwrap_or(1.0)
    }

    /// `getScrollWheelSensitivity()`.
    pub fn scroll_wheel_sensitivity(&self) -> f64 {
        lookup(
            &SCROLL_WHEEL_SENSITIVITIES,
            self.enum_id("scrollWheelSensitivity"),
        )
        .unwrap_or(1.0)
    }

    /// `getMovementSpeed()`.
    pub fn movement_speed(&self) -> f64 {
        lookup(&MOVEMENT_SPEEDS, self.enum_id("movementSpeed")).unwrap_or(1.0)
    }

    /// `getAutosaveIntervalSeconds()`: `None` when autosaving is off.
    pub fn autosave_seconds(&self) -> Option<f64> {
        let id = self.enum_id("autosaveInterval");
        AUTOSAVE_INTERVALS
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(Some(120.0), |(_, s)| *s)
    }

    /// `getDesiredFps()`: the tick rate.
    pub fn desired_fps(&self) -> f64 {
        self.enum_id("refreshRate").parse().unwrap_or(60.0)
    }

    /// The file's contents (`{ version, settings }`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut settings = Object::new();
        for (k, v) in &self.values {
            settings.insert(k.clone(), v.to_value());
        }
        for (k, v) in &self.extra {
            settings.insert(k.clone(), v.clone());
        }
        let overrides: Object = self
            .keybinding_overrides
            .iter()
            .map(|(k, code)| (k.clone(), Value::from(*code)))
            .collect();
        settings.insert("keybindingOverrides", overrides.into());
        pack(
            &Object::new()
                .with("version", SETTINGS_VERSION.into())
                .with("settings", settings.into())
                .into(),
        )
    }

    /// Reads `app_settings.bin`: migrates older files, then `verify`.
    pub fn from_bytes(file: &[u8]) -> Result<AppSettings, FileError> {
        let value = unpack(file)?;
        let Value::Object(root) = value else {
            return Err(FileError::Invalid("not an object".into()));
        };
        let version = match root.get("version") {
            Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => *n as u64,
            _ => return Err(FileError::Invalid("invalid version".into())),
        };
        if version > SETTINGS_VERSION {
            return Err(FileError::Newer(version));
        }
        let Some(Value::Object(stored)) = root.get("settings") else {
            return Err(FileError::Invalid("missing key 'settings'".into()));
        };
        // Before version 5 the settings were simply reset.
        if version < 5 {
            return Ok(AppSettings::default());
        }
        let mut raw: Vec<(String, Value)> = stored
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let mut put = |key: &str, value: Value| match raw.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => raw.push((key.to_string(), value)),
        };
        for (since, key, value) in migrations() {
            if version < since {
                put(key, value.to_value());
            }
        }
        if version < 25 {
            raw.retain(|(k, _)| k != "musicMuted" && k != "soundsMuted");
        }
        // A theme that no longer exists (from a mod) resets.
        if let Some(slot) = raw.iter_mut().find(|(k, _)| k == "theme")
            && !matches!(&slot.1, Value::String(s) if THEMES.contains(&s.as_str()))
        {
            slot.1 = Value::from("light");
        }
        let mut out = AppSettings {
            values: Vec::new(),
            keybinding_overrides: Vec::new(),
            extra: Vec::new(),
        };
        let known = defaults();
        for (key, value) in raw {
            if key == "keybindingOverrides" {
                if let Value::Object(o) = &value {
                    for (k, v) in o.iter() {
                        if let Value::Number(n) = v {
                            out.keybinding_overrides.push((k.to_string(), *n));
                        }
                    }
                }
                continue;
            }
            let Some((_, default)) = known.iter().find(|(k, _)| *k == key) else {
                out.extra.push((key, value));
                continue;
            };
            let parsed = match (default, &value) {
                (SettingValue::Bool(_), Value::Bool(b)) => Some(SettingValue::Bool(*b)),
                (SettingValue::Enum(_), Value::String(s)) => Some(SettingValue::Enum(s.clone())),
                (SettingValue::Range(_), Value::Number(n)) => Some(SettingValue::Range(*n)),
                _ => None,
            };
            match parsed.filter(|p| validate(&key, p)) {
                Some(p) => out.values.push((key, p)),
                None => {
                    return Err(FileError::Invalid(format!(
                        "Bad setting value for {key}: {value:?} @ settings version {version}"
                    )));
                }
            }
        }
        // `verify` checks every setting has a valid value.
        for (key, _) in &known {
            if out.get(key).is_none() {
                return Err(FileError::Invalid(format!(
                    "Bad setting value for {key}: undefined @ settings version {version}"
                )));
            }
        }
        Ok(out)
    }

    /// Reads the settings in `dir`, or the defaults when there are none or
    /// they can't be read (`readAsync` falls back to the defaults).
    pub fn load(dir: &Path) -> AppSettings {
        match fs::read(&dir.join(SETTINGS_FILE)) {
            Ok(bytes) => AppSettings::from_bytes(&bytes).unwrap_or_else(|e| {
                eprintln!("{SETTINGS_FILE}: {e}; using the default settings");
                AppSettings::default()
            }),
            Err(_) => AppSettings::default(),
        }
    }

    /// `writeAsync()`.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomically(&dir.join(SETTINGS_FILE), &self.to_bytes())
    }
}

fn lookup(table: &[(&str, f64)], id: &str) -> Option<f64> {
    table.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}

/// The setting handles' `validate`.
pub fn validate(id: &str, value: &SettingValue) -> bool {
    let Some((_, default)) = defaults().into_iter().find(|(k, _)| *k == id) else {
        return false;
    };
    match (default, value) {
        (SettingValue::Bool(_), SettingValue::Bool(_)) => true,
        (SettingValue::Range(_), SettingValue::Range(n)) => (0.0..=1.0).contains(n),
        (SettingValue::Enum(_), SettingValue::Enum(s)) => {
            (id == "language" && s == "auto-detect")
                || enum_options(id).is_some_and(|o| o.contains(&s.as_str()))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let s = AppSettings::default();
        assert_eq!(AppSettings::from_bytes(&s.to_bytes()).unwrap(), s);
        assert_eq!(s.autosave_seconds(), Some(120.0));
        assert_eq!(s.desired_fps(), 60.0);
        assert_eq!(s.ui_scale(), 1.0);
    }

    #[test]
    fn set_checks_values() {
        let mut s = AppSettings::default();
        assert!(s.set("uiScale", SettingValue::Enum("huge".into())));
        assert_eq!(s.ui_scale(), 1.1);
        assert!(!s.set("uiScale", SettingValue::Enum("giant".into())));
        assert!(!s.set("uiScale", SettingValue::Bool(true)));
        assert!(!s.set("soundVolume", SettingValue::Range(1.5)));
        assert!(s.set("autosaveInterval", SettingValue::Enum("disabled".into())));
        assert_eq!(s.autosave_seconds(), None);
    }

    #[test]
    fn old_files_migrate() {
        // Version 24 had mute switches and no volumes.
        let mut settings = Object::new();
        for (k, v) in defaults() {
            if !matches!(k, "soundVolume" | "musicVolume" | "pickMinerOnPatch") {
                settings.insert(k, v.to_value());
            }
        }
        settings.insert("soundsMuted", Value::Bool(true));
        settings.insert("keybindingOverrides", Object::new().into());
        let file = pack(
            &Object::new()
                .with("version", 24u64.into())
                .with("settings", settings.into())
                .into(),
        );
        let s = AppSettings::from_bytes(&file).unwrap();
        assert_eq!(s.range("soundVolume"), 0.5);
        assert!(s.bool("pickMinerOnPatch"));
        assert!(s.extra.is_empty());
    }

    #[test]
    fn newer_and_bad_files_are_refused() {
        let file = |version: u64, ui: &str| {
            let mut settings = Object::new();
            for (k, v) in defaults() {
                settings.insert(k, v.to_value());
            }
            settings.insert("uiScale", Value::from(ui));
            pack(
                &Object::new()
                    .with("version", version.into())
                    .with("settings", settings.into())
                    .into(),
            )
        };
        assert!(AppSettings::from_bytes(&file(32, "huge")).is_ok());
        assert!(matches!(
            AppSettings::from_bytes(&file(33, "huge")),
            Err(FileError::Newer(33))
        ));
        assert!(AppSettings::from_bytes(&file(32, "giant")).is_err());
    }
}
