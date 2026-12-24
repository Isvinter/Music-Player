use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::storage::set_aside;
use crate::track::Track;

/// A named, ordered collection of tracks.
///
/// Track metadata is cached in each [`Track`] when it was added; entries
/// whose file has since been deleted or moved stay in the playlist and are
/// reported by [`Playlist::missing_tracks`] instead of being dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: Uuid,
    pub name: String,
    pub tracks: Vec<Track>,
}

impl Playlist {
    pub fn new(name: impl Into<String>) -> Playlist {
        Playlist {
            id: Uuid::new_v4(),
            name: name.into(),
            tracks: Vec::new(),
        }
    }

    /// Appends `track` to the end of the playlist.
    pub fn add(&mut self, track: Track) {
        self.tracks.push(track);
    }

    /// Removes and returns the track at `index`, or `None` when `index` is
    /// out of range (playlist unchanged).
    pub fn remove(&mut self, index: usize) -> Option<Track> {
        if index >= self.tracks.len() {
            return None;
        }
        Some(self.tracks.remove(index))
    }

    /// Moves the track at `from` so that it ends up at `to`.
    ///
    /// Both indices must be in range; otherwise nothing changes and `false`
    /// is returned. Moving to the track's current position is a no-op that
    /// returns `true`.
    pub fn move_entry(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tracks.len() || to >= self.tracks.len() {
            return false;
        }
        if from == to {
            return true;
        }
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
        true
    }

    /// Indices of tracks whose file path does not exist on disk.
    pub fn missing_tracks(&self) -> Vec<usize> {
        self.tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| !track.path.exists())
            .map(|(index, _)| index)
            .collect()
    }
}

/// Error returned by [`PlaylistStore::load`].
#[derive(Debug)]
pub enum StoreError {
    /// The file exists but is not valid JSON (or not a playlist list).
    Corrupt,
    /// Any other I/O failure while reading the file.
    Io(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Corrupt => write!(f, "playlist file is corrupt or invalid JSON"),
            StoreError::Io(error) => write!(f, "failed to read playlist file: {error}"),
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

/// JSON persistence for playlists.
///
/// The default location is `<data_dir>/mp3_player/playlists.json` (see
/// [`PlaylistStore::default_path`]); tests and callers that need isolation
/// can point a store at any path via [`PlaylistStore::new`].
#[derive(Debug, Clone)]
pub struct PlaylistStore {
    path: PathBuf,
    media_root: Option<PathBuf>,
}

impl PlaylistStore {
    pub fn new(path: impl Into<PathBuf>) -> PlaylistStore {
        PlaylistStore {
            path: path.into(),
            media_root: None,
        }
    }

    /// Like [`PlaylistStore::new`], but stores track paths below `root`
    /// relative to it. iOS may move an app's folder on every update, so
    /// absolute paths would not survive there.
    pub fn with_media_root(path: impl Into<PathBuf>, root: impl Into<PathBuf>) -> PlaylistStore {
        PlaylistStore {
            path: path.into(),
            media_root: Some(root.into()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The standard location: `dirs::data_dir()/mp3_player/playlists.json`.
    /// `None` when the platform provides no data directory.
    pub fn default_path() -> Option<PathBuf> {
        dirs::data_dir().map(|dir| dir.join("mp3_player").join("playlists.json"))
    }

    /// Loads all playlists. A missing file is not an error and yields an
    /// empty list; invalid JSON yields [`StoreError::Corrupt`]. A
    /// file that cannot be loaded is kept as `<file>.corrupt`.
    pub fn load(&self) -> Result<Vec<Playlist>, StoreError> {
        let contents = match std::fs::read(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                set_aside(&self.path);
                return Err(StoreError::from(error));
            }
        };
        let mut playlists: Vec<Playlist> = serde_json::from_slice(&contents).map_err(|_| {
            set_aside(&self.path);
            StoreError::Corrupt
        })?;
        if let Some(root) = &self.media_root {
            for track in playlists.iter_mut().flat_map(|list| &mut list.tracks) {
                // Joining an absolute path keeps it as it is.
                track.path = root.join(&track.path);
            }
        }
        Ok(playlists)
    }

    /// Writes `playlists` as JSON atomically: the content is written to
    /// `<file>.tmp` and then renamed over the target, so a crash mid-write
    /// never leaves a half-written playlist file behind. Parent directories
    /// are created as needed.
    pub fn save(&self, playlists: &[Playlist]) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let contents = match &self.media_root {
            None => serde_json::to_string_pretty(playlists)?,
            Some(root) => {
                let mut relative = playlists.to_vec();
                for track in relative.iter_mut().flat_map(|list| &mut list.tracks) {
                    if let Ok(path) = track.path.strip_prefix(root) {
                        track.path = path.to_path_buf();
                    }
                }
                serde_json::to_string_pretty(&relative)?
            }
        };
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

impl Default for PlaylistStore {
    fn default() -> PlaylistStore {
        // Fall back to a relative file only when no data directory exists
        // (unusual on Linux); the normal path comes from `default_path`.
        PlaylistStore::new(Self::default_path().unwrap_or_else(|| PathBuf::from("playlists.json")))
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
            "mp3_player_playlist_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }

    fn make_track(path: &str, title: &str) -> Track {
        let mut track = Track::from_path_fallback(Path::new(path));
        track.title = title.to_owned();
        track
    }

    #[test]
    fn json_roundtrip_erhaelt_playlists_identisch() {
        let dir = temp_dir();
        let store = PlaylistStore::new(dir.path.join("playlists.json"));

        let mut first = Playlist::new("Favourites");
        let mut song_a = make_track("/music/Artist - Song A.mp3", "Song A");
        song_a.artist = Some("Artist".to_owned());
        song_a.album = Some("Album".to_owned());
        song_a.duration_secs = Some(187);
        first.add(song_a);
        first.add(make_track("/music/Other.mp3", "Other"));

        let second = Playlist::new("Empty");
        let playlists = vec![first.clone(), second];

        store.save(&playlists).expect("save should succeed");

        assert_eq!(store.load().expect("load should succeed"), playlists);
    }

    #[test]
    fn load_ohne_datei_gibt_leere_liste() {
        let dir = temp_dir();
        let store = PlaylistStore::new(dir.path.join("playlists.json"));

        assert_eq!(
            store.load().expect("missing file is not an error"),
            Vec::<Playlist>::new()
        );
    }

    #[test]
    fn korrupte_datei_gibt_corrupt_fehler() {
        let dir = temp_dir();
        let path = dir.path.join("playlists.json");
        std::fs::write(&path, "{ not valid json").expect("fixture should be writable");
        let store = PlaylistStore::new(&path);

        assert!(matches!(store.load(), Err(StoreError::Corrupt)));
    }

    #[test]
    fn move_entry_verschiebt_eintrag() {
        let mut playlist = Playlist::new("Order");
        playlist.add(make_track("/music/A.mp3", "A"));
        playlist.add(make_track("/music/B.mp3", "B"));
        playlist.add(make_track("/music/C.mp3", "C"));

        assert!(playlist.move_entry(0, 2));

        let titles: Vec<&str> = playlist.tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["B", "C", "A"]);
    }

    #[test]
    fn move_entry_ausserhalb_des_bereichs_aendert_nichts() {
        let mut playlist = Playlist::new("Order");
        playlist.add(make_track("/music/A.mp3", "A"));
        playlist.add(make_track("/music/B.mp3", "B"));

        assert!(!playlist.move_entry(0, 5));
        assert!(!playlist.move_entry(5, 0));

        let titles: Vec<&str> = playlist.tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["A", "B"]);
    }

    #[test]
    fn remove_entfernt_eintrag_und_unbekannten_index_nicht() {
        let mut playlist = Playlist::new("Order");
        playlist.add(make_track("/music/A.mp3", "A"));
        playlist.add(make_track("/music/B.mp3", "B"));

        assert_eq!(playlist.remove(0).map(|t| t.title), Some("A".to_owned()));
        assert!(playlist.remove(5).is_none());

        let titles: Vec<&str> = playlist.tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["B"]);
    }

    #[test]
    fn missing_tracks_erkennt_geloeschte_datei() {
        let dir = temp_dir();
        let present = dir.path.join("present.mp3");
        let deleted = dir.path.join("deleted.mp3");
        std::fs::write(&present, b"mp3").expect("fixture should be writable");
        std::fs::write(&deleted, b"mp3").expect("fixture should be writable");
        std::fs::remove_file(&deleted).expect("fixture should be deletable");

        let mut playlist = Playlist::new("Missing");
        playlist.add(make_track(present.to_str().expect("utf8 path"), "Present"));
        playlist.add(make_track(deleted.to_str().expect("utf8 path"), "Deleted"));
        playlist.add(make_track("/music/never-existed.mp3", "Gone"));

        assert_eq!(playlist.missing_tracks(), vec![1, 2]);
    }

    #[test]
    fn save_ist_atomar_und_hinterlaesst_keine_tmp_datei() {
        let dir = temp_dir();
        let path = dir.path.join("playlists.json");
        let store = PlaylistStore::new(&path);

        let mut playlist = Playlist::new("Atomic");
        playlist.add(make_track("/music/A.mp3", "A"));
        store
            .save(std::slice::from_ref(&playlist))
            .expect("save should succeed");

        assert!(path.exists());
        let tmp_path = PathBuf::from(format!("{}.tmp", path.display()));
        assert!(!tmp_path.exists(), "no .tmp file should remain after save");

        // A second save replaces the first, again without a leftover .tmp.
        store.save(&[]).expect("second save should succeed");
        assert!(!tmp_path.exists());
        assert_eq!(
            store.load().expect("load should succeed"),
            Vec::<Playlist>::new()
        );
    }

    #[test]
    fn speichern_nach_korrupter_datei_bewahrt_das_original() {
        let dir = temp_dir();
        let path = dir.path.join("playlists.json");
        let store = PlaylistStore::new(&path);
        // Twice, so a second corruption must not overwrite the first copy.
        for contents in ["{ broken one", "{ broken two"] {
            std::fs::write(&path, contents).expect("fixture should be writable");
            assert!(matches!(store.load(), Err(StoreError::Corrupt)));
            store.save(&[Playlist::new("Neu")]).expect("save");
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

    #[test]
    fn medienordner_darf_umziehen() {
        let dir = temp_dir();
        let path = dir.path.join("playlists.json");
        let mut playlist = Playlist::new("P");
        playlist.add(make_track("/old/Documents/Musik/A.mp3", "A"));
        playlist.add(make_track("/elsewhere/B.mp3", "B"));
        PlaylistStore::with_media_root(&path, "/old/Documents")
            .save(std::slice::from_ref(&playlist))
            .expect("save");

        let json = std::fs::read_to_string(&path).expect("file");
        assert!(!json.contains("/old"), "path must be stored relative");

        let loaded = PlaylistStore::with_media_root(&path, "/new/Documents")
            .load()
            .expect("load");
        assert_eq!(
            loaded[0].tracks[0].path,
            Path::new("/new/Documents/Musik/A.mp3")
        );
        assert_eq!(loaded[0].tracks[1].path, Path::new("/elsewhere/B.mp3"));
    }
}
