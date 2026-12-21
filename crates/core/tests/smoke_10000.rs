//! 10,000-track smoke test (Task 15).
//!
//! Builds a synthetic playlist of 10,000 entries, times an atomic
//! [`PlaylistStore::save`] followed by a [`PlaylistStore::load`], and
//! verifies the round-trip is identical and no temporary file is left
//! behind. Missing files are expected: synthetic paths do not exist on
//! disk, which is exactly the "Datei fehlt" case the persistence layer
//! must survive without dropping entries.
//!
//! Timings are printed with `--nocapture`; the assertions use a generous
//! bound (10 s each in a debug build) so slow machines do not flake,
//! while still catching pathological behaviour. The measured values
//! belong in the Task 15 report.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use core::metadata::load_track;
use core::playlist::{Playlist, PlaylistStore};
use core::track::Track;

const TRACK_COUNT: usize = 10_000;
const MAX_DURATION: Duration = Duration::from_secs(10);

/// Temporary directory that is removed when dropped.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path =
            std::env::temp_dir().join(format!("mp3_player_smoke_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/silence-10s.mp3")
        .canonicalize()
        .expect("10 s silence fixture should exist at tests/fixtures/silence-10s.mp3")
}

#[test]
fn fixture_ist_zehn_sekunden_stille_mp3() {
    let track = load_track(&fixture_path());

    assert_eq!(track.title, "silence-10s");
    assert_eq!(track.duration_secs, Some(10));
}

#[test]
fn smoke_zehntausend_eintraege_laden_und_speichern() {
    let dir = TempDir::new("10000");
    let path = dir.path.join("playlists.json");
    let store = PlaylistStore::new(&path);

    // Build: synthetic absolute paths, metadata cached as when added.
    let build_start = Instant::now();
    let mut playlist = Playlist::new("Smoke 10.000");
    for index in 0..TRACK_COUNT {
        let mut track = Track::from_path_fallback(Path::new(&format!(
            "/music/Artist {index} - Song {index}.mp3"
        )));
        track.duration_secs = Some(180);
        playlist.add(track);
    }
    let build_elapsed = build_start.elapsed();
    assert_eq!(playlist.tracks.len(), TRACK_COUNT);

    // Save (atomic: temp file + rename).
    let save_start = Instant::now();
    store
        .save(&[playlist.clone()])
        .expect("save should succeed");
    let save_elapsed = save_start.elapsed();

    let file_size = std::fs::metadata(&path)
        .expect("saved file should exist")
        .len();
    assert!(
        !PathBuf::from(format!("{}.tmp", path.display())).exists(),
        "no .tmp file should remain after save"
    );

    // Load.
    let load_start = Instant::now();
    let loaded = store.load().expect("load should succeed");
    let load_elapsed = load_start.elapsed();

    assert_eq!(loaded, vec![playlist.clone()]);
    assert_eq!(loaded[0].tracks.len(), TRACK_COUNT);

    // Every synthetic path is missing; all entries must survive as such.
    let missing_start = Instant::now();
    let missing = loaded[0].missing_tracks();
    let missing_elapsed = missing_start.elapsed();
    assert_eq!(missing.len(), TRACK_COUNT);

    eprintln!(
        "smoke 10.000: build={build_elapsed:?} save={save_elapsed:?} \
         load={load_elapsed:?} missing_tracks={missing_elapsed:?} file_size={file_size} bytes"
    );

    assert!(
        save_elapsed < MAX_DURATION,
        "save took too long: {save_elapsed:?}"
    );
    assert!(
        load_elapsed < MAX_DURATION,
        "load took too long: {load_elapsed:?}"
    );
}
