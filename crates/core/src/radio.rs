use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::storage::set_aside;

/// A manually entered internet radio station (an MP3 stream URL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioStation {
    pub id: Uuid,
    pub name: String,
    pub url: String,
    pub genre: Option<String>,
}

impl RadioStation {
    pub fn new(name: String, url: String, genre: Option<String>) -> RadioStation {
        RadioStation {
            id: Uuid::new_v4(),
            name,
            url,
            genre,
        }
    }
}

/// Error returned by [`validate_station`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadioValidationError {
    /// The trimmed name is empty.
    EmptyName,
    /// The trimmed URL is empty.
    EmptyUrl,
    /// The URL does not use the `http://` or `https://` scheme.
    InvalidScheme,
    /// Another station already uses the same (trimmed) URL.
    DuplicateUrl,
}

impl fmt::Display for RadioValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RadioValidationError::EmptyName => write!(f, "station name must not be empty"),
            RadioValidationError::EmptyUrl => write!(f, "station URL must not be empty"),
            RadioValidationError::InvalidScheme => {
                write!(f, "station URL must start with http:// or https://")
            }
            RadioValidationError::DuplicateUrl => {
                write!(f, "a station with this URL already exists")
            }
        }
    }
}

impl std::error::Error for RadioValidationError {}

/// Trims `name`, `url` and `genre`, then validates them against `existing`.
///
/// Checks run in this order: empty name, empty URL, scheme (case-insensitive
/// `http://`/`https://` prefix), duplicate URL. The duplicate check compares
/// the trimmed URL with the trimmed URL of each existing station and skips
/// the station identified by `exclude_id` (when editing it). An empty trimmed
/// genre becomes `None`.
pub fn validate_station(
    name: &str,
    url: &str,
    genre: &str,
    existing: &[RadioStation],
    exclude_id: Option<Uuid>,
) -> Result<(String, String, Option<String>), RadioValidationError> {
    let name = name.trim();
    let url = url.trim();
    let genre = genre.trim();

    if name.is_empty() {
        return Err(RadioValidationError::EmptyName);
    }
    if url.is_empty() {
        return Err(RadioValidationError::EmptyUrl);
    }
    let lower_url = url.to_ascii_lowercase();
    if !lower_url.starts_with("http://") && !lower_url.starts_with("https://") {
        return Err(RadioValidationError::InvalidScheme);
    }
    let duplicate = existing
        .iter()
        .any(|station| Some(station.id) != exclude_id && station.url.trim() == url);
    if duplicate {
        return Err(RadioValidationError::DuplicateUrl);
    }

    Ok((
        name.to_owned(),
        url.to_owned(),
        if genre.is_empty() {
            None
        } else {
            Some(genre.to_owned())
        },
    ))
}

/// Error returned by [`RadioStore::load`].
#[derive(Debug)]
pub enum StoreError {
    /// The file exists but is not valid JSON (or not a radio station list).
    Corrupt,
    /// Any other I/O failure while reading the file.
    Io(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Corrupt => write!(f, "radio file is corrupt or invalid JSON"),
            StoreError::Io(error) => write!(f, "failed to read radio file: {error}"),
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

/// JSON persistence for radio stations.
///
/// The default location is `<data_dir>/mp3_player/radios.json` (see
/// [`RadioStore::default_path`]); tests and callers that need isolation
/// can point a store at any path via [`RadioStore::new`].
#[derive(Debug, Clone)]
pub struct RadioStore {
    path: PathBuf,
}

impl RadioStore {
    pub fn new(path: impl Into<PathBuf>) -> RadioStore {
        RadioStore { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The standard location: `dirs::data_dir()/mp3_player/radios.json`.
    /// `None` when the platform provides no data directory.
    pub fn default_path() -> Option<PathBuf> {
        dirs::data_dir().map(|dir| dir.join("mp3_player").join("radios.json"))
    }

    /// Loads all radio stations. A missing file is not an error and yields an
    /// empty list; invalid JSON yields [`StoreError::Corrupt`]. A
    /// file that cannot be loaded is kept as `<file>.corrupt`.
    pub fn load(&self) -> Result<Vec<RadioStation>, StoreError> {
        let contents = match std::fs::read(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                set_aside(&self.path);
                return Err(StoreError::from(error));
            }
        };
        serde_json::from_slice(&contents).map_err(|_| {
            set_aside(&self.path);
            StoreError::Corrupt
        })
    }

    /// Writes `stations` as JSON atomically: the content is written to
    /// `<file>.tmp` and then renamed over the target, so a crash mid-write
    /// never leaves a half-written radio file behind. Parent directories
    /// are created as needed.
    pub fn save(&self, stations: &[RadioStation]) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let contents = serde_json::to_string_pretty(stations)?;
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

impl Default for RadioStore {
    fn default() -> RadioStore {
        // Fall back to a relative file only when no data directory exists
        // (unusual on Linux); the normal path comes from `default_path`.
        RadioStore::new(Self::default_path().unwrap_or_else(|| PathBuf::from("radios.json")))
    }
}

fn tmp_path_for(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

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
            "mp3_player_radio_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }

    #[test]
    fn json_roundtrip_erhaelt_sender_identisch() {
        let dir = temp_dir();
        let store = RadioStore::new(dir.path.join("radios.json"));

        let stations = vec![
            RadioStation::new(
                "Psy-Trance".to_owned(),
                "https://example.com/stream.mp3".to_owned(),
                Some("Psy-Trance".to_owned()),
            ),
            RadioStation::new(
                "Ohne Genre".to_owned(),
                "http://example.com/radio.mp3".to_owned(),
                None,
            ),
        ];

        store.save(&stations).expect("save should succeed");

        assert_eq!(store.load().expect("load should succeed"), stations);
    }

    #[test]
    fn load_ohne_datei_gibt_leere_liste() {
        let dir = temp_dir();
        let store = RadioStore::new(dir.path.join("radios.json"));

        assert_eq!(
            store.load().expect("missing file is not an error"),
            Vec::<RadioStation>::new()
        );
    }

    #[test]
    fn korrupte_datei_gibt_corrupt_fehler() {
        let dir = temp_dir();
        let path = dir.path.join("radios.json");
        std::fs::write(&path, "{ not valid json").expect("fixture should be writable");
        let store = RadioStore::new(&path);

        assert!(matches!(store.load(), Err(StoreError::Corrupt)));
    }

    #[test]
    fn validate_station_akzeptiert_http_s_gross_und_trimmt() {
        let result = validate_station(
            "  Sender  ",
            " HTTPS://example.com/stream.mp3 ",
            " Psy-Trance ",
            &[],
            None,
        );
        assert_eq!(
            result,
            Ok((
                "Sender".to_owned(),
                "HTTPS://example.com/stream.mp3".to_owned(),
                Some("Psy-Trance".to_owned())
            ))
        );
    }

    #[test]
    fn validate_station_leeres_genre_wird_none() {
        let result = validate_station("Sender", "http://example.com/s.mp3", "  ", &[], None);
        assert_eq!(
            result,
            Ok((
                "Sender".to_owned(),
                "http://example.com/s.mp3".to_owned(),
                None
            ))
        );
    }

    #[test]
    fn validate_station_lehnt_leere_namen_und_falsches_schema_ab() {
        assert!(matches!(
            validate_station(" ", "http://x/s.mp3", "", &[], None),
            Err(RadioValidationError::EmptyName)
        ));
        assert!(matches!(
            validate_station("S", "ftp://x/s.mp3", "", &[], None),
            Err(RadioValidationError::InvalidScheme)
        ));
    }

    #[test]
    fn validate_station_lehnt_leere_url_ab() {
        assert!(matches!(
            validate_station("Sender", "  ", "", &[], None),
            Err(RadioValidationError::EmptyUrl)
        ));
    }

    #[test]
    fn validate_station_erkennt_duplikat_nach_trimmen() {
        let existing = vec![RadioStation::new(
            "Alt".to_owned(),
            "http://x/s.mp3".to_owned(),
            None,
        )];
        assert!(matches!(
            validate_station("Neu", " http://x/s.mp3 ", "", &existing, None),
            Err(RadioValidationError::DuplicateUrl)
        ));
        // exclude_id: derselbe Eintrag darf sich selbst bearbeiten
        assert!(
            validate_station("Alt", "http://x/s.mp3", "", &existing, Some(existing[0].id)).is_ok()
        );
    }

    #[test]
    fn save_ist_atomar_und_hinterlaesst_keine_tmp_datei() {
        let dir = temp_dir();
        let path = dir.path.join("radios.json");
        let store = RadioStore::new(&path);

        let station = RadioStation::new("Atomic".to_owned(), "http://x/s.mp3".to_owned(), None);
        store
            .save(std::slice::from_ref(&station))
            .expect("save should succeed");

        assert!(path.exists());
        let tmp_path = PathBuf::from(format!("{}.tmp", path.display()));
        assert!(!tmp_path.exists(), "no .tmp file should remain after save");

        // A second save replaces the first, again without a leftover .tmp.
        store.save(&[]).expect("second save should succeed");
        assert!(!tmp_path.exists());
        assert_eq!(
            store.load().expect("load should succeed"),
            Vec::<RadioStation>::new()
        );
    }

    #[test]
    fn speichern_nach_korrupter_datei_bewahrt_das_original() {
        let dir = temp_dir();
        let path = dir.path.join("radios.json");
        let store = RadioStore::new(&path);
        // Twice, so a second corruption must not overwrite the first copy.
        for contents in ["{ broken one", "{ broken two"] {
            std::fs::write(&path, contents).expect("fixture should be writable");
            assert!(matches!(store.load(), Err(StoreError::Corrupt)));
            store
                .save(&[RadioStation::new("Neu".into(), "http://a".into(), None)])
                .expect("save");
        }

        assert_eq!(store.load().expect("new file loads").len(), 1);
        let mut kept: Vec<String> = std::fs::read_dir(&dir.path)
            .expect("dir")
            .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok())
            .filter(|text| text.contains("broken"))
            .collect();
        kept.sort();
        assert_eq!(kept, ["{ broken one", "{ broken two"]);
    }
}
