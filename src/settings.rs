//! User preferences, persisted as JSON in `%APPDATA%\GlassMixer\settings.json`.
//!
//! Audio levels are persisted only in user-saved presets. Windows stays authoritative
//! for live device and session volumes. "Launch at login" is not stored here either; the
//! registry Run key is its single source of truth (see `platform::startup`).

use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const SETTINGS_VERSION: u32 = 4;
pub const DEFAULT_WIDTH: f32 = 480.0;
pub const DEFAULT_HEIGHT: f32 = 720.0;
pub const MIN_WIDTH: f32 = 360.0;
pub const MIN_HEIGHT: f32 = 440.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// The visual style of the interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Classic,
    /// Stored as `liquid_glass` permanently; the id never follows the display name.
    LiquidGlass,
}

impl Style {
    pub fn label(self) -> &'static str {
        match self {
            Style::Classic => "Classic",
            Style::LiquidGlass => "Melted Glass",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// Translucent, blurred backdrop (`DWMSBT_TRANSIENTWINDOW`).
    #[default]
    Acrylic,
    /// Subtle wallpaper-tinted backdrop (`DWMSBT_MAINWINDOW`).
    Mica,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Violet,
    Blue,
    Teal,
    Green,
    Amber,
    Coral,
    Pink,
    Black,
    White,
    Graphite,
    Sand,
    Sky,
    Lime,
    Orange,
}

impl Accent {
    /// In display order. The names are stored in settings, so entries are only ever added.
    pub const ALL: [Accent; 14] = [
        Accent::Violet,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Amber,
        Accent::Coral,
        Accent::Pink,
        Accent::Black,
        Accent::White,
        Accent::Graphite,
        Accent::Sand,
        Accent::Sky,
        Accent::Lime,
        Accent::Orange,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Violet => "Violet",
            Accent::Blue => "Blue",
            Accent::Teal => "Teal",
            Accent::Green => "Green",
            Accent::Amber => "Amber",
            Accent::Coral => "Coral",
            Accent::Pink => "Pink",
            Accent::Black => "Black",
            Accent::White => "White",
            Accent::Graphite => "Graphite",
            Accent::Sand => "Sand",
            Accent::Sky => "Sky",
            Accent::Lime => "Lime",
            Accent::Orange => "Orange",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Lowers an app while another app is in the foreground (opt-in, per pinned app).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusRule {
    pub key: crate::audio::AppKey,
    pub name: String,
    /// Percent of its own volume the app keeps in the background, 0 to 90.
    #[serde(default = "default_focus_keep")]
    pub keep_percent: u8,
    #[serde(default)]
    pub mute: bool,
}

fn default_focus_keep() -> u8 {
    30
}

/// Lowers chosen apps while the microphone picks up speech. Off by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicDuckingSettings {
    pub enabled: bool,
    /// Microphone peak level that counts as speech, in percent.
    pub threshold_percent: u8,
    /// How long speech must last before ducking starts.
    pub attack_ms: u16,
    /// How long silence must last before levels come back.
    pub release_ms: u16,
    /// Percent of their own volume the targets keep, 0 to 90.
    pub keep_percent: u8,
    #[serde(deserialize_with = "read_mic_targets")]
    pub targets: Vec<crate::audio::AppKey>,
}

impl Default for MicDuckingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_percent: 10,
            attack_ms: 150,
            release_ms: 1200,
            keep_percent: 30,
            targets: Vec::new(),
        }
    }
}

/// How Solo quiets the other apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoloSettings {
    /// Percent of their own volume the other apps keep, 0 to 90.
    pub keep_percent: u8,
    /// Mute the other apps instead of lowering them.
    pub mute: bool,
}

impl Default for SoloSettings {
    fn default() -> Self {
        Self { keep_percent: 20, mute: false }
    }
}

impl SoloSettings {
    /// The multiplier applied to other apps' volume (ignored when muting).
    pub fn factor(self) -> f32 {
        f32::from(self.keep_percent.min(90)) / 100.0
    }
}

/// The interface typeface: the bundled Salted Flutters Polaris, or Google Sans for the "Windows" option.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Typeface {
    #[default]
    Polaris,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Whether `new` differs enough from the saved geometry to be worth saving.
/// A geometry saved in the old logical-point format is always replaced once.
pub fn geometry_changed(saved: Option<WindowGeometry>, saved_is_physical: bool, new: WindowGeometry) -> bool {
    !saved_is_physical
        || saved.is_none_or(|old| {
            (old.x - new.x).abs() > 0.5
                || (old.y - new.y).abs() > 0.5
                || (old.width - new.width).abs() > 0.5
                || (old.height - new.height).abs() > 0.5
        })
}

impl WindowGeometry {
    /// Returns a geometry with a sane size, or `None` if the values are unusable.
    pub fn sanitized(self) -> Option<Self> {
        let finite = [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite());
        if !finite {
            return None;
        }
        Some(Self { width: self.width.clamp(MIN_WIDTH, 4000.0), height: self.height.clamp(MIN_HEIGHT, 4000.0), ..self })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(deserialize_with = "lenient")]
    pub version: u32,
    #[serde(deserialize_with = "lenient")]
    pub theme: ThemeMode,
    #[serde(deserialize_with = "lenient")]
    pub style: Style,
    /// Refraction in the app's own controls while the Glass effect is active. On unless turned off.
    #[serde(deserialize_with = "lenient_true")]
    pub beta_refraction: bool,
    #[serde(deserialize_with = "lenient_true")]
    pub glass: bool,
    #[serde(deserialize_with = "lenient")]
    pub backdrop: Backdrop,
    #[serde(deserialize_with = "lenient")]
    pub accent: Accent,
    #[serde(deserialize_with = "lenient")]
    pub density: Density,
    #[serde(deserialize_with = "lenient")]
    pub typeface: Typeface,
    #[serde(deserialize_with = "lenient")]
    pub start_minimized: bool,
    #[serde(deserialize_with = "lenient_true")]
    pub close_to_tray: bool,
    #[serde(deserialize_with = "lenient")]
    pub minimize_to_tray: bool,
    #[serde(deserialize_with = "lenient")]
    pub show_inactive_apps: bool,
    #[serde(deserialize_with = "lenient")]
    pub show_meters: bool,
    #[serde(deserialize_with = "lenient_true")]
    pub hidden_notifications: bool,
    #[serde(deserialize_with = "read_pins")]
    pub pinned_apps: Vec<crate::audio::preferences::PinnedApp>,
    #[serde(deserialize_with = "read_presets")]
    pub presets: Vec<crate::audio::preferences::VolumePreset>,
    #[serde(deserialize_with = "read_hotkeys")]
    pub hotkeys: Vec<crate::platform::hotkeys::HotkeyBinding>,
    #[serde(deserialize_with = "lenient_step")]
    pub hotkey_step: u8,
    /// Volume change per mouse-wheel notch over a volume slider, in percent.
    #[serde(deserialize_with = "lenient_wheel_step")]
    pub wheel_step: u8,
    /// Output devices the "cycle output" shortcut switches between, in order.
    #[serde(deserialize_with = "read_pinned_devices")]
    pub pinned_devices: Vec<crate::audio::preferences::PinnedDevice>,
    #[serde(deserialize_with = "lenient")]
    pub solo: SoloSettings,
    /// Names the user gave apps, shown instead of the ones Windows reports.
    #[serde(deserialize_with = "read_app_names")]
    pub app_names: Vec<crate::audio::preferences::AppName>,
    #[serde(deserialize_with = "read_focus_rules")]
    pub focus_rules: Vec<FocusRule>,
    #[serde(deserialize_with = "lenient")]
    pub mic_ducking: MicDuckingSettings,
    #[serde(deserialize_with = "lenient")]
    pub window: Option<WindowGeometry>,
    /// Version 1 stored egui logical points; version 2 stores screen pixels.
    #[serde(deserialize_with = "lenient")]
    pub window_position_physical: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemeMode::System,
            style: Style::Classic,
            beta_refraction: true,
            glass: true,
            backdrop: Backdrop::Acrylic,
            accent: Accent::Violet,
            density: Density::Comfortable,
            typeface: Typeface::Polaris,
            start_minimized: false,
            close_to_tray: true,
            minimize_to_tray: false,
            show_inactive_apps: true,
            show_meters: true,
            hidden_notifications: true,
            pinned_apps: Vec::new(),
            presets: Vec::new(),
            hotkeys: Vec::new(),
            hotkey_step: 5,
            wheel_step: 2,
            pinned_devices: Vec::new(),
            solo: SoloSettings::default(),
            app_names: Vec::new(),
            focus_rules: Vec::new(),
            mic_ducking: MicDuckingSettings::default(),
            window: None,
            window_position_physical: false,
            extra: serde_json::Map::new(),
        }
    }
}

impl Settings {
    /// Drops stray appearance keys from the unknown fields, so that none can be written twice.
    pub(crate) fn strip_extra_appearance(&mut self) {
        self.extra.remove("style");
        self.extra.remove("beta_refraction");
    }

    pub(crate) fn limit_extra(&mut self) -> bool {
        const MAX_EXTRA_BYTES: usize = 64 * 1024;
        if serde_json::to_vec(&self.extra).is_ok_and(|bytes| bytes.len() > MAX_EXTRA_BYTES) {
            log::warn!("discarded unknown settings larger than 64 KiB");
            self.extra.clear();
            true
        } else {
            false
        }
    }
}

/// Deserializes a field, falling back to its default when the stored value is
/// invalid, so one bad value doesn't discard every other preference.
fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn lenient_true<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or(true))
}

fn list_items<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .take(128)
        .filter_map(|v| serde_json::from_value(v.clone()).ok())
        .collect())
}

fn read_pins<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::audio::preferences::PinnedApp>, D::Error> {
    Ok(crate::audio::preferences::normalize_pins(list_items(d)?))
}

fn read_presets<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::audio::preferences::VolumePreset>, D::Error> {
    Ok(list_items::<_, crate::audio::preferences::VolumePreset>(d)?.into_iter().filter_map(|p| p.sanitize()).collect())
}

fn read_hotkeys<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::platform::hotkeys::HotkeyBinding>, D::Error> {
    list_items(d)
}

fn read_pinned_devices<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<crate::audio::preferences::PinnedDevice>, D::Error> {
    Ok(crate::audio::preferences::normalize_pinned_devices(list_items(d)?))
}

fn read_focus_rules<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<FocusRule>, D::Error> {
    let mut seen = std::collections::HashSet::new();
    Ok(list_items::<_, FocusRule>(d)?
        .into_iter()
        .filter_map(|mut rule| {
            rule.key = crate::audio::preferences::normalized_key(&rule.key)?;
            (rule.key != crate::audio::AppKey::System && seen.insert(rule.key.clone())).then(|| {
                rule.keep_percent = rule.keep_percent.min(90);
                rule
            })
        })
        .take(64)
        .collect())
}

fn read_app_names<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::audio::preferences::AppName>, D::Error> {
    Ok(crate::audio::preferences::normalize_app_names(list_items(d)?))
}

fn read_mic_targets<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::audio::AppKey>, D::Error> {
    let mut seen = std::collections::HashSet::new();
    Ok(list_items::<_, crate::audio::AppKey>(d)?
        .into_iter()
        .filter_map(|key| {
            let key = crate::audio::preferences::normalized_key(&key)?;
            (key != crate::audio::AppKey::System && seen.insert(key.clone())).then_some(key)
        })
        .take(64)
        .collect())
}

fn lenient_wheel_step<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<u8>(value).ok().filter(|v| (1..=20).contains(v)).unwrap_or(2))
}

fn lenient_step<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<u8>(value).ok().filter(|v| (1..=20).contains(v)).unwrap_or(5))
}

/// Decodes a settings file: UTF-8 with or without a byte-order mark, or UTF-16
/// with one, as Notepad and PowerShell write when the file is edited by hand.
pub(crate) fn decode_text(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (units, odd) = rest.as_chunks::<2>();
        if !odd.is_empty() {
            return Err("the UTF-16 text is truncated".to_owned());
        }
        String::from_utf16(&units.iter().map(|pair| unit(*pair)).collect::<Vec<_>>())
            .map_err(|_| "the file is not valid UTF-16 text".to_owned())
    };
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8(rest.to_vec()).map_err(|_| "the file is not valid UTF-8 text".to_owned())
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, u16::from_be_bytes)
    } else {
        String::from_utf8(bytes.to_vec()).map_err(|_| "the file is not UTF-8 or UTF-16 text".to_owned())
    }
}

fn parse_settings(bytes: &[u8]) -> Result<Settings, String> {
    let mut settings: Settings = serde_json::from_str(&decode_text(bytes)?).map_err(|e| e.to_string())?;
    settings.limit_extra();
    Ok(settings)
}

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
    let tmp = path.with_extension(format!("{extension}.tmp"));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[derive(Debug)]
pub enum LoadOutcome {
    Loaded(Settings),
    /// Settings were loaded with a preservation or migration warning.
    MigratedWithWarning {
        settings: Settings,
        warning: String,
    },
    /// No settings file exists yet (first launch).
    FirstRun(Settings),
    /// The file existed but could not be used; defaults are returned.
    Recovered {
        settings: Settings,
        error: String,
    },
}

impl LoadOutcome {
    pub fn settings(&self) -> &Settings {
        match self {
            LoadOutcome::Loaded(s) | LoadOutcome::FirstRun(s) => s,
            LoadOutcome::MigratedWithWarning { settings, .. } | LoadOutcome::Recovered { settings, .. } => settings,
        }
    }

    pub fn warning(&self) -> Option<&str> {
        match self {
            LoadOutcome::MigratedWithWarning { warning, .. } => Some(warning),
            LoadOutcome::Recovered { error, .. } => Some(error),
            LoadOutcome::Loaded(_) | LoadOutcome::FirstRun(_) => None,
        }
    }

    pub fn into_settings(self) -> Settings {
        match self {
            LoadOutcome::Loaded(s) | LoadOutcome::FirstRun(s) => s,
            LoadOutcome::MigratedWithWarning { settings, .. } | LoadOutcome::Recovered { settings, .. } => settings,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: PathBuf,
    /// Shared by renderer/startup clones: fallback defaults must never replace
    /// preferences that this store failed to read. A successful reload clears it.
    load_failed: Arc<AtomicBool>,
    #[cfg(test)]
    fail_backup_commit: bool,
}

impl SettingsStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            path: dir.into().join("settings.json"),
            load_failed: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            fail_backup_commit: false,
        }
    }

    /// `%APPDATA%\GlassMixer` (roaming, per user).
    pub fn default_dir() -> Option<PathBuf> {
        #[cfg(debug_assertions)]
        if let Some(dir) = std::env::var_os("GLASS_MIXER_DEV_PROFILE").map(PathBuf::from)
            && dir.is_absolute()
        {
            return Some(dir);
        }
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GlassMixer"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where the untouched copy of an older-format file is kept, e.g.
    /// `settings.v1.backup.json` for a file written by Glass Mixer 0.1.
    pub fn migration_backup_path(&self, version: u32) -> PathBuf {
        self.path.with_file_name(format!("settings.v{version}.backup.json"))
    }

    fn is_valid_backup_file(path: &Path, expected_version: u32) -> bool {
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let Ok(bytes) = fs::read(path) else {
            return false;
        };
        parse_settings(&bytes).is_ok_and(|s| s.version == expected_version)
    }

    /// Copies an older-format file byte for byte before it is rewritten in the
    /// current format, so it can be restored when going back to an older release.
    /// An existing valid backup is never overwritten.
    fn back_up_before_migration(&self, version: u32, original: &[u8]) -> io::Result<()> {
        let backup = self.migration_backup_path(version);
        self.back_up_to(&backup, version, original)
    }

    fn back_up_to(&self, backup: &Path, version: u32, original: &[u8]) -> io::Result<()> {
        if let Ok(meta) = fs::metadata(backup) {
            if !meta.is_file() {
                return Err(io::Error::other(format!(
                    "backup path {} exists and is not a regular file",
                    backup.display()
                )));
            }
            if Self::is_valid_backup_file(backup, version) {
                return Ok(());
            }
            log::warn!(
                "existing backup {} is incomplete or invalid for version {version}; replacing it",
                backup.display()
            );
        }
        if let Some(dir) = backup.parent() {
            fs::create_dir_all(dir)?;
        }
        #[cfg(test)]
        if self.fail_backup_commit {
            let tmp = backup.with_extension("json.tmp");
            let mut file = fs::File::create(&tmp)?;
            io::Write::write_all(&mut file, &original[..original.len().min(8)])?;
            file.sync_all()?;
            drop(file);
            let _ = fs::remove_file(tmp);
            return Err(io::Error::other("simulated backup commit failure after partial write"));
        }
        let write_result = write_atomically(backup, original);
        if let Err(err) = write_result {
            log::warn!("couldn't back up version {version} settings: {err}");
            return Err(err);
        }
        log::info!("settings version {version} backed up to {}", backup.display());
        Ok(())
    }

    fn preservation_backup(&self, bytes: &[u8], settings: &Settings) -> Option<(PathBuf, bool)> {
        if settings.version > SETTINGS_VERSION {
            return Some((self.path.with_file_name(format!("settings.v{}.newer.backup.json", settings.version)), true));
        }
        if settings.version < SETTINGS_VERSION {
            return None;
        }
        let original: serde_json::Value = serde_json::from_str(&decode_text(bytes).ok()?).ok()?;
        let mut normalized = settings.clone();
        normalized.window = normalized.window.and_then(WindowGeometry::sanitized);
        let retained = serde_json::to_value(normalized).ok()?;
        crate::transfer::differs(&original, &retained)
            .then(|| (self.path.with_file_name("settings.lossy.backup.json"), false))
    }

    fn preserve_original(&self, preferred: &Path, version: u32, original: &[u8]) -> io::Result<PathBuf> {
        let stem =
            preferred.file_stem().and_then(|s| s.to_str()).ok_or_else(|| io::Error::other("invalid backup name"))?;
        for n in 1..=10_000 {
            let candidate =
                if n == 1 { preferred.to_owned() } else { preferred.with_file_name(format!("{stem}.{n}.json")) };
            match fs::read(&candidate) {
                Ok(bytes)
                    if parse_settings(&bytes).is_ok_and(|saved| saved.version == version) && bytes != original =>
                {
                    continue;
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            self.back_up_to(&candidate, version, original)?;
            return Ok(candidate);
        }
        Err(io::Error::other("too many existing settings backups"))
    }

    /// Preserve damaged input before replacing it, without removing the source.
    fn back_up_damaged_file(&self, original: &[u8]) -> io::Result<()> {
        let backup = self.path.with_extension("json.bad");
        if fs::read(&backup).is_ok_and(|saved| saved == original) {
            return Ok(());
        }
        write_atomically(&backup, original)?;
        if fs::read(&backup)? != original {
            return Err(io::Error::other("the damaged settings backup did not match the original bytes"));
        }
        Ok(())
    }

    pub fn load(&self) -> LoadOutcome {
        let bytes = match fs::read(&self.path) {
            Ok(b) => {
                self.load_failed.store(false, Ordering::Relaxed);
                b
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.load_failed.store(false, Ordering::Relaxed);
                return LoadOutcome::FirstRun(Settings::default());
            }
            Err(e) => {
                self.load_failed.store(true, Ordering::Relaxed);
                log::warn!("couldn't read settings {}: {e}; using defaults", self.path.display());
                return LoadOutcome::Recovered {
                    settings: Settings::default(),
                    error: format!(
                        "Couldn't read settings ({e}). Using defaults for this session. Saving is disabled until settings can be loaded successfully; restart Glass Mixer after resolving the problem."
                    ),
                };
            }
        };
        match parse_settings(&bytes) {
            Ok(mut s) => {
                s.window = s.window.and_then(WindowGeometry::sanitized);
                if s.version < SETTINGS_VERSION {
                    let old_version = s.version;
                    match self.back_up_before_migration(old_version, &bytes) {
                        Ok(()) => {
                            s.version = SETTINGS_VERSION;
                            LoadOutcome::Loaded(s)
                        }
                        Err(e) => LoadOutcome::MigratedWithWarning {
                            settings: s,
                            warning: format!(
                                "Preferences were loaded, but the backup copy ({}) could not be created ({e}). The original settings file will not be overwritten until the backup succeeds.",
                                self.migration_backup_path(old_version).display()
                            ),
                        },
                    }
                } else if let Some((backup, newer)) = self.preservation_backup(&bytes, &s) {
                    let warning = match self.preserve_original(&backup, s.version, &bytes) {
                        Ok(saved) if newer => format!(
                            "These settings were written by a newer Glass Mixer. A copy was kept as {}.",
                            saved.display()
                        ),
                        Ok(saved) => {
                            format!("Some settings could not be read. A copy was kept as {}.", saved.display())
                        }
                        Err(e) => format!(
                            "The settings backup ({}) could not be created ({e}). The original settings file will not be overwritten until the backup succeeds.",
                            backup.display()
                        ),
                    };
                    LoadOutcome::MigratedWithWarning { settings: s, warning }
                } else {
                    LoadOutcome::Loaded(s)
                }
            }
            Err(e) => {
                let backup = self.path.with_extension("json.bad");
                let preservation = match self.back_up_damaged_file(&bytes) {
                    Ok(()) => format!("The old file was kept as {}.", backup.display()),
                    Err(error) => format!(
                        "The backup copy ({}) could not be created ({error}). The original file is unchanged and will not be overwritten until the backup succeeds.",
                        backup.display()
                    ),
                };
                let error = format!("Settings file was damaged ({e}); using defaults. {preservation}");
                log::warn!("{error}");
                LoadOutcome::Recovered { settings: Settings::default(), error }
            }
        }
    }

    /// Writes atomically through a synced temporary file. An older-format file is
    /// only replaced once its migration backup exists.
    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if self.load_failed.load(Ordering::Relaxed) {
            return Err(io::Error::other(
                "refusing to replace settings after a failed load; reload them successfully before saving",
            ));
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let existing = match fs::read(&self.path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            // Locked or access denied: replacing it could destroy preferences that were never loaded.
            Err(e) => {
                return Err(io::Error::new(
                    e.kind(),
                    format!("the existing settings file couldn't be read, so it was not replaced ({e})"),
                ));
            }
        };
        if let Some(existing_bytes) = &existing {
            match parse_settings(existing_bytes) {
                Ok(existing_settings) if existing_settings.version < SETTINGS_VERSION => {
                    self.back_up_before_migration(existing_settings.version, existing_bytes)?;
                }
                Ok(existing_settings) => {
                    if let Some((backup, _)) = self.preservation_backup(existing_bytes, &existing_settings) {
                        self.preserve_original(&backup, existing_settings.version, existing_bytes)?;
                    }
                }
                Err(_) => self.back_up_damaged_file(existing_bytes)?,
            }
        }
        if settings.version < SETTINGS_VERSION
            && !Self::is_valid_backup_file(&self.migration_backup_path(settings.version), settings.version)
        {
            return Err(io::Error::other(format!(
                "refusing to overwrite settings before version {} backup ({}) is created",
                settings.version,
                self.migration_backup_path(settings.version).display()
            )));
        }
        let mut to_save = settings.clone();
        if to_save.version < SETTINGS_VERSION {
            to_save.version = SETTINGS_VERSION;
        }
        to_save.strip_extra_appearance();
        let json = serde_json::to_string_pretty(&to_save).map_err(io::Error::other)?;
        write_atomically(&self.path, json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_saved_only_for_real_changes_or_legacy_files() {
        let saved = WindowGeometry { x: 100.0, y: 80.0, width: 480.0, height: 720.0 };
        assert!(geometry_changed(None, true, saved), "nothing saved yet");
        assert!(!geometry_changed(Some(saved), true, saved), "identical geometry");
        let nudged = WindowGeometry { x: 100.4, width: 480.3, ..saved };
        assert!(!geometry_changed(Some(saved), true, nudged), "sub-pixel jitter is not saved");
        for moved in [
            WindowGeometry { x: 101.0, ..saved },
            WindowGeometry { y: 79.0, ..saved },
            WindowGeometry { width: 500.0, ..saved },
            WindowGeometry { height: 700.0, ..saved },
        ] {
            assert!(geometry_changed(Some(saved), true, moved), "{moved:?} should be saved");
        }
        assert!(geometry_changed(Some(saved), false, saved), "a version-1 (logical point) file is rewritten once");
    }

    #[test]
    fn the_typeface_defaults_to_polaris_and_survives_a_bad_value() {
        let old: Settings = serde_json::from_str(r#"{"version":4,"theme":"dark"}"#).unwrap();
        assert_eq!(old.typeface, Typeface::Polaris);
        let windows: Settings = serde_json::from_str(r#"{"typeface":"system"}"#).unwrap();
        assert_eq!(windows.typeface, Typeface::System);
        let bad: Settings = serde_json::from_str(r#"{"typeface":"comic","theme":"light"}"#).unwrap();
        assert_eq!((bad.typeface, bad.theme), (Typeface::Polaris, ThemeMode::Light), "only the bad field resets");
        assert!(serde_json::to_string(&windows).unwrap().contains(r#""typeface":"system""#));
    }

    #[test]
    fn new_fields_default_when_missing_and_recover_from_bad_values() {
        let old: Settings = serde_json::from_str(r#"{"version":4,"theme":"dark"}"#).unwrap();
        assert_eq!((old.wheel_step, old.solo, old.pinned_devices.len()), (2, SoloSettings::default(), 0));
        let text = serde_json::json!({
            "version": 4,
            "wheel_step": 50,
            "solo": {"keep_percent": "loud", "mute": true},
            "pinned_devices": [
                {"id": "{0.0.0.00000000}.{a}", "name": "Headset"},
                {"id": "{0.0.0.00000000}.{A}", "name": "Duplicate"},
                {"name": "no id"}
            ]
        })
        .to_string();
        let s: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(s.wheel_step, 2, "out-of-range wheel steps fall back to the default");
        assert_eq!(s.solo, SoloSettings::default(), "one bad solo field resets only the solo settings");
        assert_eq!(s.pinned_devices.len(), 1);
        assert_eq!(s.pinned_devices[0].name, "Headset");
        assert_eq!(SoloSettings { keep_percent: 200, mute: false }.factor(), 0.9, "never louder than 90 %");
        let rules = serde_json::json!({
            "focus_rules": [
                {"key": {"exe": "C:\\Games\\GAME.EXE"}, "name": "Game", "keep_percent": 250},
                {"key": {"exe": "c:\\games\\game.exe"}, "name": "Duplicate"},
                {"key": "system", "name": "System sounds"},
                {"key": {"pid": 4}, "name": "Transient"}
            ],
            "mic_ducking": {"enabled": true, "targets": [{"exe": "c:\\music.exe"}]}
        });
        let s: Settings = serde_json::from_str(&rules.to_string()).unwrap();
        assert_eq!(s.focus_rules.len(), 1, "duplicates, System sounds and process IDs are dropped");
        assert_eq!(s.focus_rules[0].keep_percent, 90);
        assert!(s.mic_ducking.enabled);
        assert_eq!(s.mic_ducking.attack_ms, 150, "missing fields keep their defaults");
    }

    #[test]
    fn saved_pins_presets_and_shortcuts_parse_independently() {
        let text = serde_json::json!({
            "version": 4,
            "pinned_apps": [
                {"key":{"exe":"C:\\Apps\\A.EXE"},"name":"A","exe_path":null,"aumid":null},
                {"key":{"pid":10},"name":"transient","exe_path":null,"aumid":null},
                {"key":{"exe":"c:\\apps\\a.exe"},"name":"duplicate","exe_path":null,"aumid":null},
                "invalid"
            ],
            "presets": [
                {"name":"One","entries":[{"key":"system","name":"System sounds","volume":0.4,"muted":false}]},
                {"name":"Partial","entries":[
                    {"key":{"exe":"C:\\Apps\\B.EXE"},"name":"B","volume":0.6,"muted":true},
                    {"key":"system","name":"bad","volume":"oops","muted":false}
                ],"apply_on_start":"oops"}
            ],
            "hotkeys": [
                {"action":"VolumeUp","chord":"Ctrl+Alt+F23"},
                {"action":"VolumeDown","chord":7}
            ],
            "hotkey_step": 99,
            "future": {"known":true}
        })
        .to_string();
        let settings: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(settings.pinned_apps.len(), 1);
        assert_eq!(settings.presets.len(), 2);
        assert_eq!(settings.hotkeys.len(), 1);
        assert_eq!(settings.hotkey_step, 5);
        assert!(settings.extra.contains_key("future"));
        assert_eq!(settings.presets[0].entries[0].volume, 0.4);
        assert_eq!(settings.presets[1].name, "Partial");
        assert_eq!(settings.presets[1].entries.len(), 1);
        assert_eq!(settings.presets[1].entries[0].volume, 0.6);
        assert!(!settings.presets[1].apply_on_start);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(
            format!("glass-mixer-test-{name}-{}-{:?}", std::process::id(), std::time::SystemTime::now())
                .replace([':', ' ', '{', '}', ','], "_"),
        );
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_enable_glass_and_tray() {
        let s = Settings::default();
        assert!(s.glass, "glass must be enabled by default");
        assert!(s.close_to_tray);
        assert_eq!(s.theme, ThemeMode::System);
        assert_eq!(s.backdrop, Backdrop::Acrylic);
    }

    #[test]
    fn first_run_when_missing() {
        let store = SettingsStore::new(temp_dir("missing"));
        assert!(matches!(store.load(), LoadOutcome::FirstRun(_)));
    }

    /// A settings file as written by Glass Mixer 0.1.0.
    const V1_FILE: &str = r#"{
  "version": 1,
  "theme": "dark",
  "glass": true,
  "backdrop": "acrylic",
  "accent": "coral",
  "density": "compact",
  "start_minimized": false,
  "close_to_tray": true,
  "minimize_to_tray": false,
  "show_inactive_apps": true,
  "show_meters": true,
  "window": { "x": 465.0, "y": 145.0, "width": 511.0, "height": 640.0 }
}"#;

    #[test]
    fn an_older_format_file_is_backed_up_untouched_before_migration() {
        let dir = temp_dir("migrate");
        let store = SettingsStore::new(&dir);
        fs::write(store.path(), V1_FILE).unwrap();
        let loaded = store.load().into_settings();
        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert_eq!((loaded.theme, loaded.accent, loaded.density), (ThemeMode::Dark, Accent::Coral, Density::Compact));
        assert!(!loaded.window_position_physical, "version 1 stored logical points");
        let backup = store.migration_backup_path(1);
        assert_eq!(backup.file_name().unwrap(), "settings.v1.backup.json");
        assert_eq!(fs::read_to_string(&backup).unwrap(), V1_FILE, "the backup is the original text");

        // Saving in the new format leaves the backup alone, and a later load of an
        // old file never replaces the first backup.
        store.save(&loaded).unwrap();
        assert!(fs::read_to_string(store.path()).unwrap().contains("\"version\": 4"));
        fs::write(store.path(), V1_FILE.replace("coral", "blue")).unwrap();
        store.load();
        assert_eq!(fs::read_to_string(&backup).unwrap(), V1_FILE, "the first backup is kept");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn current_lossless_files_are_not_backed_up() {
        {
            let (name, text) = ("current", r#"{"version":4,"theme":"dark"}"#);
            let dir = temp_dir(name);
            let store = SettingsStore::new(&dir);
            fs::write(store.path(), text).unwrap();
            let outcome = store.load();
            assert!(outcome.warning().is_none());
            let loaded = outcome.into_settings();
            store.save(&loaded).unwrap();
            let backups: Vec<_> = fs::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().contains("backup"))
                .collect();
            assert!(backups.is_empty(), "{name}: unexpected backup {backups:?}");
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn newer_and_lossy_files_are_preserved_before_save() {
        for (name, text, backup_name) in [
            ("newer", r#"{"version":9,"theme":"future","future_option":{"value":7}}"#, "settings.v9.newer.backup.json"),
            ("lossy", r#"{"version":4,"theme":"future"}"#, "settings.lossy.backup.json"),
        ] {
            let dir = temp_dir(name);
            let store = SettingsStore::new(&dir);
            fs::write(store.path(), text).unwrap();
            let outcome = store.load();
            assert!(outcome.warning().is_some(), "{name} must show a warning");
            let backup = dir.join(backup_name);
            assert_eq!(fs::read(&backup).unwrap(), text.as_bytes());
            store.save(&outcome.into_settings()).unwrap();
            assert_eq!(fs::read(&backup).unwrap(), text.as_bytes());
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_failed_lossy_backup_blocks_save_until_it_can_be_created() {
        let dir = temp_dir("lossy-backup-failure");
        let store = SettingsStore::new(&dir);
        let original = r#"{"version":4,"theme":"future"}"#;
        fs::write(store.path(), original).unwrap();
        let backup = dir.join("settings.lossy.backup.json");
        fs::create_dir_all(&backup).unwrap();
        let outcome = store.load();
        assert!(outcome.warning().is_some());
        let settings = outcome.into_settings();
        assert!(store.save(&settings).is_err());
        assert_eq!(fs::read_to_string(store.path()).unwrap(), original);
        fs::remove_dir(&backup).unwrap();
        store.save(&settings).unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_existing_valid_lossy_backup_is_kept_and_new_bytes_are_also_preserved() {
        let dir = temp_dir("multiple-lossy-backups");
        let store = SettingsStore::new(&dir);
        let first = r#"{"version":4,"theme":"first-future-value"}"#;
        let second = r#"{"version":4,"theme":"second-future-value"}"#;
        fs::write(dir.join("settings.lossy.backup.json"), first).unwrap();
        fs::write(store.path(), second).unwrap();
        let outcome = store.load();
        assert!(outcome.warning().is_some());
        store.save(&outcome.into_settings()).unwrap();
        assert_eq!(fs::read_to_string(dir.join("settings.lossy.backup.json")).unwrap(), first);
        assert_eq!(fs::read_to_string(dir.join("settings.lossy.backup.2.json")).unwrap(), second);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn backup_failure_prevents_overwriting_original_until_resolved() {
        let dir = temp_dir("backup-fail");
        let store = SettingsStore::new(&dir);
        fs::write(store.path(), V1_FILE).unwrap();
        let backup = store.migration_backup_path(1);
        // 1. A directory at the backup path makes creating the backup file fail.
        fs::create_dir_all(&backup).unwrap();
        let outcome = store.load();
        let warning = outcome.warning().expect("backup failure must surface a warning");
        assert!(warning.contains("settings.v1.backup.json"), "unexpected warning: {warning}");
        let loaded = outcome.into_settings();
        assert_eq!(loaded.version, 1, "schema must not promote before backup is preserved");
        assert_eq!((loaded.theme, loaded.accent, loaded.density), (ThemeMode::Dark, Accent::Coral, Density::Compact));

        // Saving while the backup path is still obstructed must fail and leave the v1 source untouched.
        assert!(store.save(&loaded).is_err(), "save must fail while backup is obstructed by a directory");
        assert_eq!(fs::read_to_string(store.path()).unwrap(), V1_FILE, "original v1 file must remain untouched");

        // 2. Remove the directory obstruction, but simulate a partial write/commit failure.
        fs::remove_dir_all(&backup).unwrap();
        let failing_store = SettingsStore { fail_backup_commit: true, ..store.clone() };
        assert!(failing_store.load().warning().is_some());
        assert!(failing_store.save(&loaded).is_err(), "simulated partial backup commit failure must block save");
        assert!(!backup.exists(), "failed partial backup commit must not leave a backup file");
        assert!(!backup.with_extension("json.tmp").exists(), "temporary backup file must be cleaned up");
        assert_eq!(fs::read_to_string(store.path()).unwrap(), V1_FILE, "original v1 file must remain untouched");

        // 3. An incomplete/corrupt existing regular file at the backup path is not accepted as a valid backup,
        // and once writing is unobstructed, retry replaces it with a complete backup and completes migration.
        fs::write(&backup, "{\"version\":1,").unwrap();
        assert!(!SettingsStore::is_valid_backup_file(&backup, 1));
        store.save(&loaded).expect("retry after obstruction removal should back up and save");
        assert_eq!(fs::read_to_string(&backup).unwrap(), V1_FILE, "complete backup must be created on retry");
        assert!(fs::read_to_string(store.path()).unwrap().contains("\"version\": 4"));
        let _ = fs::remove_dir_all(dir);

        // 4. Leniently recovered version-0 file (e.g. malformed `"version": "bad"`) also blocks overwrite
        // while `settings.v0.backup.json` is obstructed, and retries cleanly once the obstruction is removed.
        let v0_dir = temp_dir("backup-v0-fail");
        let v0_store = SettingsStore::new(&v0_dir);
        let v0_text = r#"{"version":"bad","theme":"dark"}"#;
        fs::write(v0_store.path(), v0_text).unwrap();
        let v0_backup = v0_store.migration_backup_path(0);
        fs::create_dir_all(&v0_backup).unwrap();
        let v0_outcome = v0_store.load();
        assert!(v0_outcome.warning().is_some(), "version-0 backup failure must warn");
        let v0_loaded = v0_outcome.into_settings();
        assert_eq!(v0_loaded.version, 0);
        assert_eq!(v0_loaded.theme, ThemeMode::Dark);
        assert!(v0_store.save(&v0_loaded).is_err(), "save must fail while settings.v0.backup.json is a directory");
        assert_eq!(fs::read_to_string(v0_store.path()).unwrap(), v0_text, "source must remain untouched");
        fs::remove_dir_all(&v0_backup).unwrap();
        v0_store.save(&v0_loaded).expect("removing settings.v0.backup.json obstruction must let save retry");
        assert_eq!(fs::read_to_string(&v0_backup).unwrap(), v0_text, "v0 backup must preserve original text");
        assert!(SettingsStore::is_valid_backup_file(&v0_backup, 0));
        assert!(fs::read_to_string(v0_store.path()).unwrap().contains("\"version\": 4"));
        let _ = fs::remove_dir_all(v0_dir);
    }

    #[test]
    fn round_trip() {
        let dir = temp_dir("roundtrip");
        let store = SettingsStore::new(&dir);
        let s = Settings {
            theme: ThemeMode::Light,
            glass: false,
            backdrop: Backdrop::Mica,
            accent: Accent::Teal,
            density: Density::Compact,
            start_minimized: true,
            window: Some(WindowGeometry { x: 10.0, y: 20.0, width: 500.0, height: 700.0 }),
            ..Settings::default()
        };
        store.save(&s).unwrap();
        match store.load() {
            LoadOutcome::Loaded(loaded) => assert_eq!(loaded, s),
            other => panic!("unexpected {other:?}"),
        }
        store.save(&s).expect("updating an existing settings file");
        assert!(!dir.join("settings.json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn stored_accent_names_never_change() {
        let names = Accent::ALL.map(|a| serde_json::to_value(a).unwrap().as_str().unwrap().to_owned());
        let expected = [
            "violet", "blue", "teal", "green", "amber", "coral", "pink", "black", "white", "graphite", "sand", "sky",
            "lime", "orange",
        ];
        assert_eq!(names, expected);
        for (accent, name) in Accent::ALL.into_iter().zip(expected) {
            assert_eq!(serde_json::from_value::<Accent>(name.into()).unwrap(), accent);
            assert_eq!(accent.label().to_lowercase(), name);
        }
        assert_eq!(Accent::default(), Accent::Violet);
    }

    #[test]
    fn unknown_values_fall_back_per_field() {
        let dir = temp_dir("lenient");
        fs::write(dir.join("settings.json"), r#"{"accent":"neon","glass":false,"theme":"dark","future_option":42}"#)
            .unwrap();
        let s = SettingsStore::new(&dir).load().into_settings();
        assert_eq!(s.accent, Accent::Violet);
        assert!(!s.glass);
        assert_eq!(s.theme, ThemeMode::Dark);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_boolean_preserves_other_fields_and_newer_schema_fields() {
        let dir = temp_dir("future");
        fs::write(dir.join("settings.json"), r#"{"version":99,"glass":"bad","theme":"dark","future_option":{"x":1}}"#)
            .unwrap();
        let store = SettingsStore::new(&dir);
        let s = store.load().into_settings();
        assert_eq!(s.version, 99);
        assert!(s.glass);
        assert_eq!(s.theme, ThemeMode::Dark);
        store.save(&s).unwrap();
        let value: serde_json::Value = serde_json::from_str(&fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(value["future_option"]["x"], 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_used() {
        let dir = temp_dir("corrupt");
        fs::write(dir.join("settings.json"), "{ not json").unwrap();
        let outcome = SettingsStore::new(&dir).load();
        assert!(matches!(outcome, LoadOutcome::Recovered { .. }));
        assert_eq!(outcome.settings(), &Settings::default());
        assert!(dir.join("settings.json.bad").exists());
        let _ = fs::remove_dir_all(dir);
    }

    fn utf16(text: &str, little_endian: bool) -> Vec<u8> {
        let mut bytes = if little_endian { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        for unit in text.encode_utf16() {
            bytes.extend(if little_endian { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        bytes
    }

    #[test]
    fn hand_edited_files_with_a_byte_order_mark_or_utf16_load_normally() {
        let text = r#"{"version":4,"theme":"dark","accent":"teal","show_meters":false}"#;
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice(text.as_bytes());
        for (name, bytes) in [("utf8-bom", utf8_bom), ("utf16le", utf16(text, true)), ("utf16be", utf16(text, false))] {
            let dir = temp_dir(name);
            let store = SettingsStore::new(&dir);
            fs::write(store.path(), &bytes).unwrap();
            let outcome = store.load();
            assert!(matches!(outcome, LoadOutcome::Loaded(_)), "{name}: {outcome:?}");
            let s = outcome.into_settings();
            assert_eq!((s.theme, s.accent, s.show_meters), (ThemeMode::Dark, Accent::Teal, false), "{name}");
            assert!(!dir.join("settings.json.bad").exists(), "{name}: a valid file must not be set aside");
            // The next save rewrites it as plain UTF-8 that still loads.
            store.save(&s).unwrap();
            assert!(fs::read_to_string(store.path()).unwrap().starts_with('{'), "{name}");
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn undecodable_bytes_are_kept_aside_like_damaged_json() {
        let dir = temp_dir("bad-encoding");
        let store = SettingsStore::new(&dir);
        let garbage = [0x7B, 0xC3, 0x28, 0xFF, 0x7D];
        fs::write(store.path(), garbage).unwrap();
        let outcome = store.load();
        assert!(matches!(outcome, LoadOutcome::Recovered { .. }), "{outcome:?}");
        assert_eq!(fs::read(dir.join("settings.json.bad")).unwrap(), garbage, "the original bytes are kept");
        let truncated_utf16 = [0xFF, 0xFE, 0x7B];
        fs::write(store.path(), truncated_utf16).unwrap();
        assert!(matches!(store.load(), LoadOutcome::Recovered { .. }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_migration_backup_keeps_the_exact_bytes_of_a_bom_file() {
        let dir = temp_dir("migrate-bom");
        let store = SettingsStore::new(&dir);
        let mut original = vec![0xEF, 0xBB, 0xBF];
        original.extend_from_slice(V1_FILE.as_bytes());
        fs::write(store.path(), &original).unwrap();
        let loaded = store.load().into_settings();
        assert_eq!((loaded.version, loaded.accent), (SETTINGS_VERSION, Accent::Coral));
        let backup = store.migration_backup_path(1);
        assert_eq!(fs::read(&backup).unwrap(), original, "the backup is byte-for-byte the original");
        assert!(SettingsStore::is_valid_backup_file(&backup, 1), "a BOM backup is still recognised as valid");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_existing_file_that_cannot_be_read_is_never_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 0x4;
        let dir = temp_dir("unreadable");
        let store = SettingsStore::new(&dir);
        let original = r#"{"version":4,"theme":"dark","accent":"pink"}"#;
        fs::write(store.path(), original).unwrap();
        // Held open without read sharing: reading fails, but a rename over it would succeed.
        let lock = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(store.path()).unwrap();
        let outcome = store.load();
        assert!(matches!(outcome, LoadOutcome::Recovered { .. }), "{outcome:?}");
        assert!(store.save(&outcome.into_settings()).is_err(), "save must refuse to replace an unreadable file");
        drop(lock);
        assert_eq!(fs::read_to_string(store.path()).unwrap(), original, "the unread original must survive");
        assert!(!dir.join("settings.json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_transient_load_failure_blocks_saves_until_a_successful_reload() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = temp_dir("transient-read-failure");
        let store = SettingsStore::new(&dir);
        let original = br#"{"version":4,"theme":"dark","accent":"pink","show_meters":false}"#;
        fs::write(store.path(), original).unwrap();
        let lock = fs::OpenOptions::new().read(true).share_mode(4).open(store.path()).unwrap();
        let outcome = store.load();
        assert!(matches!(outcome, LoadOutcome::Recovered { .. }));
        let mut defaults = outcome.into_settings();
        // Geometry changes can cause a save without any settings interaction.
        defaults.window = Some(WindowGeometry { x: 40.0, y: 50.0, width: 480.0, height: 720.0 });
        drop(lock);
        assert!(store.clone().save(&defaults).is_err(), "a clone must retain failed-load protection after unlocking");
        assert_eq!(fs::read(store.path()).unwrap(), original);
        assert!(!dir.join("settings.json.tmp").exists());

        let mut recovered = store.load().into_settings();
        assert_eq!((recovered.theme, recovered.accent), (ThemeMode::Dark, Accent::Pink));
        recovered.show_meters = true;
        store.save(&recovered).expect("successful reload permits intentional changes");
        assert!(store.load().settings().show_meters);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_damaged_file_backup_blocks_overwrite_and_retries_safely() {
        use std::os::windows::fs::OpenOptionsExt;
        for locked in [false, true] {
            let dir = temp_dir(if locked { "bad-backup-locked" } else { "bad-backup-directory" });
            let store = SettingsStore::new(&dir);
            let original = [0x7b, 0xc3, 0x28, 0xff, 0x7d];
            fs::write(store.path(), original).unwrap();
            let backup = dir.join("settings.json.bad");
            let obstruction = if locked {
                fs::write(&backup, b"previous damaged contents").unwrap();
                Some(fs::OpenOptions::new().read(true).share_mode(0).open(&backup).unwrap())
            } else {
                fs::create_dir(&backup).unwrap();
                None
            };
            let outcome = store.load();
            let warning = outcome.warning().unwrap();
            assert!(!warning.contains("old file was kept"), "must not claim a failed backup succeeded: {warning}");
            let defaults = outcome.into_settings();
            assert!(store.save(&defaults).is_err(), "save must refuse while backup is obstructed");
            assert_eq!(fs::read(store.path()).unwrap(), original);
            drop(obstruction);
            if locked {
                fs::remove_file(&backup).unwrap();
            } else {
                fs::remove_dir(&backup).unwrap();
            }
            store.save(&defaults).expect("retry preserves the original before saving defaults");
            assert_eq!(fs::read(&backup).unwrap(), original);
            assert!(matches!(store.load(), LoadOutcome::Loaded(_)));
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn window_geometry_is_sanitized() {
        let g = WindowGeometry { x: 0.0, y: 0.0, width: 10.0, height: 99999.0 }.sanitized().unwrap();
        assert_eq!(g.width, MIN_WIDTH);
        assert_eq!(g.height, 4000.0);
        assert!(WindowGeometry { x: f32::NAN, y: 0.0, width: 400.0, height: 400.0 }.sanitized().is_none());
    }

    /// Settings saved by unmodified 0.8.0 after an edit, including fields it did not know.
    const ROLLBACK_AFTER_080_EDIT: &str = r#"{
  "version": 4,
  "theme": "dark",
  "glass": true,
  "backdrop": "acrylic",
  "accent": "teal",
  "density": "comfortable",
  "typeface": "polaris",
  "start_minimized": false,
  "close_to_tray": true,
  "minimize_to_tray": false,
  "show_inactive_apps": true,
  "show_meters": true,
  "hidden_notifications": true,
  "pinned_apps": [],
  "presets": [],
  "hotkeys": [],
  "hotkey_step": 5,
  "wheel_step": 2,
  "pinned_devices": [],
  "solo": {
    "keep_percent": 20,
    "mute": false
  },
  "app_names": [],
  "focus_rules": [],
  "mic_ducking": {
    "enabled": false,
    "threshold_percent": 10,
    "attack_ms": 150,
    "release_ms": 1200,
    "keep_percent": 30,
    "targets": []
  },
  "window": null,
  "window_position_physical": false,
  "style": "liquid_glass",
  "unrelated_future": {
    "note": "keep",
    "x": [
      1,
      2
    ]
  }
}"#;

    #[test]
    fn refraction_is_on_by_default_and_an_opt_out_survives_saving_and_an_older_version() {
        let dir = temp_dir("refraction");
        let store = SettingsStore::new(&dir);
        for enabled in [false, true] {
            let mut s: Settings =
                serde_json::from_value(serde_json::json!({"version": 4, "beta_refraction": enabled, "future": 7}))
                    .unwrap();
            assert!(!s.extra.contains_key("beta_refraction"));
            s.extra.insert("beta_refraction".into(), (!enabled).into());
            store.save(&s).unwrap();
            let raw = fs::read_to_string(store.path()).unwrap();
            assert_eq!(raw.matches("beta_refraction").count(), 1);
            // 0.8.0 does not know the key. It carries it along when it saves.
            #[derive(Serialize, Deserialize)]
            struct Older {
                theme: ThemeMode,
                #[serde(flatten)]
                extra: serde_json::Map<String, serde_json::Value>,
            }
            let mut older: Older = serde_json::from_str(&raw).unwrap();
            older.theme = ThemeMode::Light;
            fs::write(store.path(), serde_json::to_string(&older).unwrap()).unwrap();
            let back = store.load().into_settings();
            assert_eq!((back.beta_refraction, back.theme), (enabled, ThemeMode::Light));
            assert_eq!(back.extra["future"], 7);
        }
        for raw in [r#"{}"#, r#"{"version":4,"theme":"dark"}"#, r#"{"beta_refraction":null}"#] {
            assert!(serde_json::from_str::<Settings>(raw).unwrap().beta_refraction, "{raw}");
        }
        assert!(serde_json::from_str::<Settings>(r#"{"beta_refraction":true,"beta_refraction":false}"#).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_or_invalid_style_falls_back_to_classic_and_keeps_other_fields() {
        for text in [
            r#"{"version":4,"theme":"dark","accent":"teal"}"#,
            r#"{"version":4,"theme":"dark","accent":"teal","style":"glass"}"#,
            r#"{"version":4,"theme":"dark","accent":"teal","style":7}"#,
            r#"{"version":4,"theme":"dark","accent":"teal","style":null}"#,
            r#"{"version":4,"theme":"dark","accent":"teal","style":{"id":"liquid_glass"}}"#,
        ] {
            let s: Settings = serde_json::from_str(text).unwrap();
            assert_eq!(s.style, Style::Classic, "{text}");
            assert_eq!((s.theme, s.accent), (ThemeMode::Dark, Accent::Teal), "{text}");
        }
    }

    #[test]
    fn style_round_trips_both_values_with_the_permanent_liquid_glass_id() {
        assert_eq!(Style::Classic.label(), "Classic");
        assert_eq!(Style::LiquidGlass.label(), "Melted Glass");
        let dir = temp_dir("style-roundtrip");
        let store = SettingsStore::new(&dir);
        for (style, stored) in [(Style::Classic, "classic"), (Style::LiquidGlass, "liquid_glass")] {
            let s = Settings { style, ..Settings::default() };
            store.save(&s).unwrap();
            let text = fs::read_to_string(store.path()).unwrap();
            assert!(text.contains(&format!("\"style\": \"{stored}\"")), "{text}");
            match store.load() {
                LoadOutcome::Loaded(loaded) => assert_eq!(loaded.style, style),
                other => panic!("unexpected {other:?}"),
            }
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_fields_survive_load_and_save_together_with_style() {
        let dir = temp_dir("style-extra");
        let store = SettingsStore::new(&dir);
        fs::write(store.path(), r#"{"version":4,"theme":"dark","style":"liquid_glass","future_option":{"x":1}}"#)
            .unwrap();
        let outcome = store.load();
        assert!(outcome.warning().is_none(), "{outcome:?}");
        let loaded = outcome.into_settings();
        assert_eq!(loaded.style, Style::LiquidGlass);
        assert_eq!(loaded.extra.get("future_option"), Some(&serde_json::json!({"x": 1})));
        store.save(&loaded).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(saved["style"], "liquid_glass");
        assert_eq!(saved["future_option"], serde_json::json!({"x": 1}));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_real_rollback_fixture_keeps_style_theme_accent_and_unknown_fields() {
        let dir = temp_dir("rollback-080");
        let store = SettingsStore::new(&dir);
        fs::write(store.path(), ROLLBACK_AFTER_080_EDIT).unwrap();
        let outcome = store.load();
        assert!(matches!(outcome, LoadOutcome::Loaded(_)), "{outcome:?}");
        let loaded = outcome.into_settings();
        assert_eq!(loaded.style, Style::LiquidGlass);
        assert_eq!(loaded.theme, ThemeMode::Dark);
        assert_eq!(loaded.accent, Accent::Teal);
        assert_eq!(loaded.extra.get("unrelated_future"), Some(&serde_json::json!({"note": "keep", "x": [1, 2]})));
        store.save(&loaded).unwrap();
        let text = fs::read_to_string(store.path()).unwrap();
        assert_eq!(text.matches("\"style\"").count(), 1, "{text}");
        let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["style"], "liquid_glass");
        assert_eq!(saved["unrelated_future"]["note"], "keep");
        let _ = fs::remove_dir_all(dir);
    }

    /// Style and refraction are known here, so they take no room from the unknown settings.
    #[test]
    fn unknown_settings_are_kept_up_to_64_kib_and_appearance_survives_beyond() {
        let dir = temp_dir("extra-limit");
        let store = SettingsStore::new(&dir);
        for over in [0, 1] {
            let future = "x".repeat(64 * 1024 - r#"{"future":""}"#.len() + over);
            let raw =
                serde_json::json!({"version": 4, "style": "liquid_glass", "beta_refraction": false, "future": future});
            fs::write(store.path(), raw.to_string()).unwrap();
            store.save(&store.load().into_settings()).unwrap();
            let back = store.load().into_settings();
            assert_eq!((back.style, back.beta_refraction), (Style::LiquidGlass, false));
            assert_eq!(back.extra.contains_key("future"), over == 0, "{over} over the limit");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stray_style_in_extra_is_not_written_twice_on_save() {
        let dir = temp_dir("extra-style");
        let store = SettingsStore::new(&dir);
        let mut settings = Settings { style: Style::LiquidGlass, ..Settings::default() };
        settings.extra.insert("style".into(), serde_json::Value::String("classic".into()));
        store.save(&settings).unwrap();
        let text = fs::read_to_string(store.path()).unwrap();
        assert_eq!(text.matches("\"style\"").count(), 1, "{text}");
        assert!(text.contains(r#""style": "liquid_glass""#), "{text}");
        assert!(!text.contains("classic"), "{text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_duplicate_style_key_is_recovered_and_original_bytes_are_kept() {
        let dir = temp_dir("duplicate-style");
        let store = SettingsStore::new(&dir);
        let original = br#"{"version":4,"theme":"dark","style":"liquid_glass","style":"classic"}"#;
        fs::write(store.path(), original).unwrap();
        let outcome = store.load();
        assert!(matches!(outcome, LoadOutcome::Recovered { .. }), "{outcome:?}");
        assert_eq!(fs::read(dir.join("settings.json.bad")).unwrap(), original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn mic_ducking_targets_are_normalized_deduplicated_and_capped() {
        use crate::audio::AppKey;
        let mut raw = vec![
            AppKey::System,
            AppKey::Pid(123),
            AppKey::Exe(r"C:\Games\GAME.EXE".into()),
            AppKey::Exe(r"c:\games\game.exe".into()),
        ];
        for i in 0..80 {
            raw.push(AppKey::Exe(format!(r"C:\Apps\app{i}.exe")));
        }
        let targets_json = serde_json::to_string(&raw).unwrap();
        let json = format!(r#"{{"version":4,"mic_ducking":{{"targets":{targets_json}}}}}"#);
        let parsed: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.mic_ducking.targets.len(), 64);
        assert_eq!(parsed.mic_ducking.targets[0], AppKey::Exe(r"c:\games\game.exe".into()));
        assert!(!parsed.mic_ducking.targets.contains(&AppKey::System));
        assert!(!parsed.mic_ducking.targets.contains(&AppKey::Pid(123)));
    }
}
