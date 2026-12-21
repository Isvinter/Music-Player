use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A single audio track, with metadata cached at the time it was added.
///
/// `title`, `artist`, `album` and `duration_secs` start as filename-derived
/// fallback values (see [`Track::from_path_fallback`]) and are refined by
/// ID3 extraction when available.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: Uuid,
    pub path: PathBuf,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u64>,
}

impl Track {
    /// Builds a track from its file path alone, without reading the file.
    ///
    /// The title is the file stem (name without extension). If the stem
    /// contains ` - `, the part before the *first* occurrence is the artist
    /// and the remainder is the title; otherwise there is no artist.
    /// `album` and `duration_secs` are `None` until metadata is extracted.
    pub fn from_path_fallback(path: &Path) -> Track {
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();

        let (artist, title) = match stem.split_once(" - ") {
            Some((artist, title)) if !artist.trim().is_empty() && !title.trim().is_empty() => {
                (Some(artist.trim().to_owned()), title.trim().to_owned())
            }
            _ => (None, stem),
        };

        Track {
            id: Uuid::new_v4(),
            path: path.to_path_buf(),
            title,
            artist,
            album: None,
            duration_secs: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parst_künstler_und_titel() {
        let track = Track::from_path_fallback(Path::new("Pink Floyd - Another Brick.mp3"));

        assert_eq!(track.artist.as_deref(), Some("Pink Floyd"));
        assert_eq!(track.title, "Another Brick");
    }

    #[test]
    fn ohne_trennstrich_nur_titel() {
        let track = Track::from_path_fallback(Path::new("Unbekannt.mp3"));

        assert_eq!(track.artist, None);
        assert_eq!(track.title, "Unbekannt");
    }

    #[test]
    fn doppeltrennstrich() {
        let track = Track::from_path_fallback(Path::new("Artist - Song - Live.mp3"));

        assert_eq!(track.artist.as_deref(), Some("Artist"));
        assert_eq!(track.title, "Song - Live");
    }

    #[test]
    fn pfad_wird_absolut_bewahrt() {
        let path = Path::new("/music/Pink Floyd - Another Brick.mp3");

        let track = Track::from_path_fallback(path);

        assert_eq!(track.path, path);
        assert!(track.path.is_absolute());
    }
}
