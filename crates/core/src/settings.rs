//! User settings shared by the desktop and the iOS app.
//!
//! Persisted as JSON in the app data directory via [`SettingsStore`],
//! written atomically (temp file + rename, like
//! [`crate::playlist::PlaylistStore`]). [`Settings`] is only the on-disk
//! snapshot; the running app keeps its own state. The [`PresetStore`]
//! lives inside it so user EQ presets survive restarts.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::presets::PresetStore;
use crate::storage::set_aside;

/// Widest stored width accepted from the settings file.
const MAX_COLUMN_WIDTH: f32 = 4_000.0;

/// The selectable visualizer bar counts.
pub const VISUALIZER_BAR_CHOICES: [usize; 3] = [16, 32, 64];

/// On-disk settings snapshot: visualizer options, volume memory and the
/// user EQ presets (with their default). Missing fields take their
/// default, so files written by older versions stay valid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub visualizer_bars: usize,
    pub visualizer_gradient: bool,
    pub remember_volume: bool,
    pub volume: f32,
    pub preset_store: PresetStore,
    /// Last equalizer curve. The desktop app starts with the default
    /// preset instead and leaves this unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq_gains: Option<[f32; 10]>,
    /// Widths of the playlist columns artist, album and duration.
    pub playlist_columns: [f32; 3],
    /// Widths of the radio columns genre and URL.
    pub radio_columns: [f32; 2],
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            visualizer_bars: 32,
            visualizer_gradient: false,
            remember_volume: false,
            volume: 1.0,
            preset_store: PresetStore::default(),
            eq_gains: None,
            playlist_columns: [190.0, 190.0, 64.0],
            radio_columns: [160.0, 360.0],
        }
    }
}

impl Settings {
    /// Brings a deserialized snapshot into a usable range: an unknown
    /// bar count falls back to 32, a non-finite or out-of-range volume
    /// falls back to 1.0 / clamps to `0.0..=1.0`.
    fn normalized(mut self) -> Self {
        if !VISUALIZER_BAR_CHOICES.contains(&self.visualizer_bars) {
            self.visualizer_bars = 32;
        }
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let defaults = Settings::default();
        sanitize_widths(&mut self.playlist_columns, &defaults.playlist_columns);
        sanitize_widths(&mut self.radio_columns, &defaults.radio_columns);
        self
    }
}

/// Error returned by [`SettingsStore::load`].
#[derive(Debug)]
pub enum StoreError {
    /// The file exists but is not valid JSON (or not a settings object).
    Corrupt,
    /// Any other I/O failure while reading the file.
    Io(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Corrupt => write!(f, "settings file is corrupt or invalid JSON"),
            StoreError::Io(error) => write!(f, "failed to read settings file: {error}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Corrupt => None,
            StoreError::Io(error) => Some(error),
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> StoreError {
        StoreError::Io(error)
    }
}

/// JSON persistence for [`Settings`].
///
/// The default location is `<data_dir>/mp3_player/settings.json` (see
/// [`SettingsStore::default_path`]); tests and callers that need
/// isolation can point a store at any path via [`SettingsStore::new`].
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> SettingsStore {
        SettingsStore { path: path.into() }
    }

    /// The standard location: `dirs::data_dir()/mp3_player/settings.json`.
    /// `None` when the platform provides no data directory.
    pub fn default_path() -> Option<PathBuf> {
        dirs::data_dir().map(|dir| dir.join("mp3_player").join("settings.json"))
    }

    /// Loads the settings. A missing file is not an error and yields the
    /// defaults; invalid JSON yields [`StoreError::Corrupt`]. Loaded
    /// values are normalized (see [`Settings::normalized`]). A file that
    /// cannot be loaded is kept as `<file>.corrupt`.
    pub fn load(&self) -> Result<Settings, StoreError> {
        let contents = match std::fs::read(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(error) => {
                set_aside(&self.path);
                return Err(StoreError::from(error));
            }
        };
        Ok(serde_json::from_slice::<Settings>(&contents)
            .map_err(|_| {
                set_aside(&self.path);
                StoreError::Corrupt
            })?
            .normalized())
    }

    /// Writes `settings` as JSON atomically: the content is written to
    /// `<file>.tmp` and then renamed over the target, so a crash mid-write
    /// never leaves a half-written settings file behind. Parent
    /// directories are created as needed.
    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let contents = serde_json::to_string_pretty(settings)?;
        let tmp_path = tmp_path_for(&self.path);
        if let Err(error) = std::fs::write(&tmp_path, contents)
            .and_then(|()| std::fs::rename(&tmp_path, &self.path))
        {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(error);
        }
        Ok(())
    }
}

impl Default for SettingsStore {
    fn default() -> SettingsStore {
        // Fall back to a relative file only when no data directory exists
        // (unusual on Linux); the normal path comes from `default_path`.
        SettingsStore::new(Self::default_path().unwrap_or_else(|| PathBuf::from("settings.json")))
    }
}

fn tmp_path_for(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", path.display()))
}

/// Replaces stored widths that make no sense by their default.
fn sanitize_widths(stored: &mut [f32], defaults: &[f32]) {
    for (width, default) in stored.iter_mut().zip(defaults) {
        // Shrunk columns of a narrow window may be below the drag minimum.
        if !(1.0..=MAX_COLUMN_WIDTH).contains(width) {
            *width = *default;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::presets::EqPreset;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Temporary directory that is removed when dropped.
    struct TempDir {
        path: PathBuf,
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_dir() -> TempDir {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "mp3_player_settings_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }

    fn sample_settings() -> Settings {
        Settings {
            visualizer_bars: 64,
            visualizer_gradient: true,
            remember_volume: true,
            volume: 0.42,
            preset_store: PresetStore {
                user_presets: vec![EqPreset {
                    name: "Mein".to_owned(),
                    gains_db: [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                }],
                default_name: Some("Mein".to_owned()),
            },
            ..Settings::default()
        }
    }

    #[test]
    fn defaults_sind_32_balken_flach_ohne_merken() {
        let settings = Settings::default();
        assert_eq!(settings.visualizer_bars, 32);
        assert!(!settings.visualizer_gradient);
        assert!(!settings.remember_volume);
        assert_eq!(settings.volume, 1.0);
        assert_eq!(settings.preset_store, PresetStore::default());
    }

    #[test]
    fn json_roundtrip_erhaelt_settings_identisch() {
        let settings = sample_settings();
        let json = serde_json::to_string(&settings).expect("settings should serialize");
        let decoded: Settings =
            serde_json::from_str(&json).expect("settings JSON should deserialize");
        assert_eq!(decoded, settings);
    }

    #[test]
    fn load_ohne_datei_gibt_defaults() {
        let dir = temp_dir();
        let store = SettingsStore::new(dir.path.join("settings.json"));

        assert_eq!(
            store.load().expect("missing file is not an error"),
            Settings::default()
        );
    }

    #[test]
    fn korrupte_datei_gibt_corrupt_fehler() {
        let dir = temp_dir();
        let path = dir.path.join("settings.json");
        std::fs::write(&path, "{ not valid json").expect("fixture should be writable");
        let store = SettingsStore::new(&path);

        assert!(matches!(store.load(), Err(StoreError::Corrupt)));
    }

    #[test]
    fn load_normalisiert_unbekannte_balkenzahl_und_lautstaerke() {
        let dir = temp_dir();
        let path = dir.path.join("settings.json");
        std::fs::write(
            &path,
            r#"{"visualizer_bars":25,"visualizer_gradient":false,"remember_volume":true,"volume":1.7,"preset_store":{"user_presets":[],"default_name":null}}"#,
        )
        .expect("fixture should be writable");
        let store = SettingsStore::new(&path);

        let loaded = store.load().expect("valid JSON should load");
        assert_eq!(loaded.visualizer_bars, 32);
        assert_eq!(loaded.volume, 1.0);
    }

    #[test]
    fn save_ist_atomar_und_roundtrip_ueber_die_datei() {
        let dir = temp_dir();
        let path = dir.path.join("nested").join("settings.json");
        let store = SettingsStore::new(&path);
        let settings = sample_settings();

        store.save(&settings).expect("save should succeed");
        assert!(path.exists());
        let tmp_path = PathBuf::from(format!("{}.tmp", path.display()));
        assert!(!tmp_path.exists(), "no .tmp file should remain after save");
        assert_eq!(
            store.load().expect("load should succeed"),
            settings,
            "user presets and default must survive the file round trip"
        );
    }

    #[test]
    fn fehlende_felder_verwerfen_die_einstellungen_nicht() {
        let dir = temp_dir();
        let path = dir.path.join("settings.json");
        std::fs::write(
            &path,
            r#"{"volume":0.4,"preset_store":{"user_presets":[{"name":"Mein","gains_db":[1,0,0,0,0,0,0,0,0,0]}]}}"#,
        )
        .expect("fixture should be writable");

        let loaded = SettingsStore::new(&path).load().expect("old file loads");

        assert_eq!(loaded.volume, 0.4);
        assert_eq!(loaded.visualizer_bars, 32);
        assert_eq!(loaded.preset_store.user_presets[0].name, "Mein");
    }

    #[test]
    fn korrupte_einstellungen_bleiben_nach_speichern_erhalten() {
        let dir = temp_dir();
        let path = dir.path.join("settings.json");
        std::fs::write(&path, "{ broken").expect("fixture should be writable");
        let store = SettingsStore::new(&path);
        assert!(store.load().is_err());
        store.save(&Settings::default()).expect("save");

        let kept = std::fs::read_dir(&dir.path)
            .expect("dir")
            .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok())
            .any(|text| text == "{ broken");
        assert!(kept, "the corrupt file must survive as a backup");
    }

    #[test]
    fn spaltenbreiten_ueberstehen_neustart_und_defekte_werte() {
        let dir = temp_dir();
        let store = SettingsStore::new(dir.path.join("settings.json"));
        let mut settings = Settings {
            eq_gains: Some([1.0; 10]),
            playlist_columns: [250.0, 120.0, 70.0],
            radio_columns: [90.0, 300.0],
            ..Settings::default()
        };
        store.save(&settings).expect("save");
        assert_eq!(store.load().expect("load"), settings);

        settings.radio_columns = [-1.0, 300.0];
        store.save(&settings).expect("save");
        let loaded = store.load().expect("load");
        assert_eq!(
            loaded.radio_columns,
            [Settings::default().radio_columns[0], 300.0]
        );
    }

    #[test]
    fn unbrauchbare_breiten_werden_ersetzt() {
        let mut stored = [f32::NAN, -5.0, 120.0];
        sanitize_widths(&mut stored, &[190.0, 191.0, 64.0]);
        assert_eq!(stored, [190.0, 191.0, 120.0]);
    }

    #[test]
    fn eq_kurve_wird_nur_gespeichert_wenn_gesetzt() {
        let plain = serde_json::to_string(&Settings::default()).expect("json");
        assert!(!plain.contains("eq_gains"), "desktop file stays as it was");

        let settings = Settings {
            eq_gains: Some([3.0; 10]),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).expect("json");
        let loaded: Settings = serde_json::from_str(&json).expect("settings");
        assert_eq!(loaded.eq_gains, Some([3.0; 10]));
    }
}
