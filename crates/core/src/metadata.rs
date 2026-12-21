use std::path::Path;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;

use crate::track::Track;

/// Loads a track from `path`, preferring ID3 tags over the filename.
///
/// Starts from [`Track::from_path_fallback`] and replaces each field
/// individually when a tag provides a non-empty value, because tags are
/// heterogeneous: a file may carry a title but no artist, for example.
/// The duration comes from the file's audio properties, not from a tag.
///
/// Any I/O or parse error (missing file, non-MP3 content, truncated tag)
/// yields the filename fallback without panicking.
pub fn load_track(path: &Path) -> Track {
    let mut track = Track::from_path_fallback(path);

    let Ok(parsed) = lofty::read_from_path(path) else {
        return track;
    };

    if let Some(tag) = parsed.primary_tag() {
        if let Some(title) = non_empty(tag.title()) {
            track.title = title;
        }
        if let Some(artist) = non_empty(tag.artist()) {
            track.artist = Some(artist);
        }
        if let Some(album) = non_empty(tag.album()) {
            track.album = Some(album);
        }
    }

    let duration = parsed.properties().duration();
    if !duration.is_zero() {
        track.duration_secs = Some(duration.as_secs());
    }

    track
}

/// Returns the tag value trimmed, or `None` when it is missing or blank.
fn non_empty(value: Option<std::borrow::Cow<'_, str>>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Temporary file (in a unique directory, so the file keeps its exact
    /// name) that is removed when dropped.
    struct TempFile {
        path: PathBuf,
        dir: PathBuf,
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_dir(&self.dir);
        }
    }

    fn write_temp_mp3(file_name: &str, contents: &[u8]) -> TempFile {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "mp3_player_metadata_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&dir).expect("temp dir should be creatable");
        let path = dir.join(file_name);
        std::fs::write(&path, contents).expect("temp file should be writable");
        TempFile { path, dir }
    }

    /// Builds a minimal ID3v2.3 tag (Latin-1 text frames) with the given
    /// `(frame id, text)` pairs. No MP3 audio frames are included.
    fn id3v2_tag(frames: &[(&str, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (id, text) in frames {
            let mut payload = vec![0x00_u8]; // encoding: Latin-1
            payload.extend_from_slice(text.as_bytes());
            payload.push(0x00);

            let mut frame = Vec::new();
            frame.extend_from_slice(id.as_bytes());
            frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            frame.extend_from_slice(&[0x00, 0x00]); // flags
            frame.extend_from_slice(&payload);
            body.extend(frame);
        }

        // Header: "ID3", version 2.3, flags 0, synchsafe body size.
        let mut header = Vec::with_capacity(10);
        header.extend_from_slice(b"ID3");
        header.extend_from_slice(&[0x03, 0x00, 0x00]);
        let size = body.len();
        for shift in [21, 14, 7, 0] {
            header.push(((size >> shift) & 0x7F) as u8);
        }
        header.extend(body);
        header
    }

    /// MP3 file contents: an optional ID3v2.3 tag followed by `frame_count`
    /// minimal MPEG1 Layer III frames (128 kbps, 44100 Hz, 417 bytes each;
    /// lofty requires two consecutive frames to confirm a sync).
    fn mp3_contents(tag_frames: &[(&str, &str)], frame_count: usize) -> Vec<u8> {
        let mut contents = if tag_frames.is_empty() {
            Vec::new()
        } else {
            id3v2_tag(tag_frames)
        };
        for _ in 0..frame_count {
            contents.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            contents.resize(contents.len() + 413, 0x00);
        }
        contents
    }

    #[test]
    fn ohne_tags_faellt_auf_dateinamen_zurueck() {
        let file = write_temp_mp3("Pink Floyd - Another Brick.mp3", b"not mp3 data");

        let track = load_track(&file.path);

        assert_eq!(track.path, file.path);
        assert_eq!(track.artist.as_deref(), Some("Pink Floyd"));
        assert_eq!(track.title, "Another Brick");
        assert_eq!(track.album, None);
        assert_eq!(track.duration_secs, None);
    }

    #[test]
    fn nicht_existierender_pfad_faellt_zurueck() {
        let path = std::env::temp_dir()
            .join("mp3_player_metadata_test_missing")
            .join("Gone.mp3");
        assert!(!path.exists());

        let track = load_track(&path);

        assert_eq!(track.path, path);
        assert_eq!(track.artist, None);
        assert_eq!(track.title, "Gone");
        assert_eq!(track.album, None);
        assert_eq!(track.duration_secs, None);
    }

    #[test]
    fn id3_tags_ueberschreiben_dateinamen() {
        let contents = mp3_contents(
            &[
                ("TIT2", "Real Title"),
                ("TPE1", "Real Artist"),
                ("TALB", "Real Album"),
            ],
            2,
        );
        let file = write_temp_mp3("Filename Artist - Filename Title.mp3", &contents);

        let track = load_track(&file.path);

        assert_eq!(track.title, "Real Title");
        assert_eq!(track.artist.as_deref(), Some("Real Artist"));
        assert_eq!(track.album.as_deref(), Some("Real Album"));
    }

    #[test]
    fn teilweise_tags_feldweise_fallback() {
        let contents = mp3_contents(&[("TIT2", "Tagged Title")], 2);
        let file = write_temp_mp3("Filename Artist - Filename Title.mp3", &contents);

        let track = load_track(&file.path);

        // Tagged title wins; untagged artist falls back to the filename,
        // untagged album stays None (no all-or-nothing fallback).
        assert_eq!(track.title, "Tagged Title");
        assert_eq!(track.artist.as_deref(), Some("Filename Artist"));
        assert_eq!(track.album, None);
    }

    #[test]
    fn dauer_aus_dateieigenschaften() {
        // 50 frames at 1152 samples / 44100 Hz = about 1.3 s.
        let file = write_temp_mp3("Unbekannt.mp3", &mp3_contents(&[], 50));

        let track = load_track(&file.path);

        assert_eq!(track.title, "Unbekannt");
        assert_eq!(track.duration_secs, Some(1));
    }
}
