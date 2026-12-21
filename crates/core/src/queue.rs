use rand::Rng;
use uuid::Uuid;

use crate::playlist::Playlist;

/// Repeat behaviour at the end of a [`Queue`] (and for automatic advances
/// when a track finishes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Wrap from the last track back to the first.
    All,
    /// Repeat the current track on automatic advances only; a manual
    /// `next` still moves to the next track.
    One,
}

/// Playback order as a snapshot of track ids taken from a playlist.
///
/// [`Queue::from_playlist`] copies the playlist's track ids into a
/// `Vec<Uuid>` (optionally shuffled with a Fisher–Yates shuffle), so later
/// changes to the playlist do not affect a queue that is already playing.
/// The current track starts at the first entry of the snapshot.
///
/// `next(auto)` advances and returns the new current track id:
/// * `auto && Repeat::One` returns the current track again (no advance);
/// * at the last track with `Repeat::All` it wraps to the first track;
/// * at the last track otherwise (including manual `next` under
///   `Repeat::One`) it returns `None` and stays on the last track.
///
/// `previous(position_secs)` restarts the current track when more than
/// 3.0 seconds have played; otherwise it moves to the previous track, or
/// restarts the first track when already at the first track. An empty
/// queue always yields `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Queue {
    entries: Vec<Uuid>,
    position: usize,
    /// Repeat mode consulted by [`Queue::next`]. Defaults to [`Repeat::Off`].
    pub repeat: Repeat,
}

impl Queue {
    /// Creates an empty queue.
    pub fn new() -> Queue {
        Queue::default()
    }

    /// Creates a snapshot queue from `playlist`.
    ///
    /// With `shuffle == false` the playlist order is kept; with
    /// `shuffle == true` the ids are shuffled with a Fisher–Yates shuffle.
    /// The queue starts at the first entry (if any) and with
    /// [`Repeat::Off`].
    pub fn from_playlist(playlist: &Playlist, shuffle: bool) -> Queue {
        let mut entries: Vec<Uuid> = playlist.tracks.iter().map(|track| track.id).collect();
        if shuffle {
            shuffle_entries(&mut entries);
        }
        Queue {
            entries,
            position: 0,
            repeat: Repeat::Off,
        }
    }

    /// Creates a snapshot queue from `playlist`, starting at `start_index`
    /// (e.g. the track a double-click picked).
    ///
    /// Without shuffle the order is the playlist rotated left by
    /// `start_index`: the start track first, then the following tracks,
    /// then the tracks before the start track. With shuffle the start
    /// track is still first; the remaining tracks follow in a shuffled
    /// order. An out-of-range `start_index` clamps to the last track
    /// (an empty playlist yields an empty queue).
    pub fn from_playlist_at(playlist: &Playlist, shuffle: bool, start_index: usize) -> Queue {
        if playlist.tracks.is_empty() {
            return Queue::new();
        }
        let start_index = start_index.min(playlist.tracks.len() - 1);
        let start_id = playlist.tracks[start_index].id;
        let mut entries: Vec<Uuid> = playlist.tracks.iter().map(|track| track.id).collect();
        if shuffle {
            // Track ids are unique, so removing the start id leaves
            // exactly the remaining tracks to shuffle.
            entries.retain(|id| *id != start_id);
            shuffle_entries(&mut entries);
            entries.insert(0, start_id);
        } else {
            entries.rotate_left(start_index);
        }
        Queue {
            entries,
            position: 0,
            repeat: Repeat::Off,
        }
    }

    /// The id of the current track, or `None` for an empty queue.
    pub fn current(&self) -> Option<Uuid> {
        self.entries.get(self.position).copied()
    }

    /// The snapshot entries in playback order.
    pub fn entries(&self) -> &[Uuid] {
        &self.entries
    }

    /// Whether the queue has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Advances to the next track and returns its id.
    ///
    /// See the type-level documentation for the repeat rules. Returning
    /// `None` (empty queue, or at the last track without wrapping) leaves
    /// the position unchanged.
    pub fn next(&mut self, auto: bool) -> Option<Uuid> {
        if self.is_empty() {
            return None;
        }
        if auto && self.repeat == Repeat::One {
            return self.current();
        }
        if self.position + 1 < self.entries.len() {
            self.position += 1;
        } else if self.repeat == Repeat::All {
            self.position = 0;
        } else {
            return None;
        }
        self.current()
    }

    /// Moves backwards according to the 3-second rule and returns the
    /// resulting current track id.
    ///
    /// When `position_secs > 3.0` the current track is returned again
    /// (restart it). Otherwise the previous track is returned, or the
    /// first track again when already at the first track. An empty queue
    /// yields `None`.
    pub fn previous(&mut self, position_secs: f64) -> Option<Uuid> {
        if self.is_empty() {
            return None;
        }
        if position_secs > 3.0 {
            return self.current();
        }
        if self.position > 0 {
            self.position -= 1;
        }
        self.current()
    }
}

/// Fisher–Yates shuffle of `entries` in place.
fn shuffle_entries(entries: &mut [Uuid]) {
    let mut rng = rand::thread_rng();
    for index in (1..entries.len()).rev() {
        let swap_with = rng.gen_range(0..=index);
        entries.swap(index, swap_with);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::playlist::Playlist;
    use crate::track::Track;

    /// Builds a playlist with `count` tracks and returns it together with
    /// their ids in playlist order.
    fn make_playlist(count: usize) -> (Playlist, Vec<Uuid>) {
        let mut playlist = Playlist::new("Test");
        let mut ids = Vec::new();
        for index in 0..count {
            let track = Track::from_path_fallback(Path::new(&format!("/music/Track {index}.mp3")));
            ids.push(track.id);
            playlist.add(track);
        }
        (playlist, ids)
    }

    #[test]
    fn ohne_shuffle_behält_reihenfolge_und_current_ist_erster() {
        let (playlist, ids) = make_playlist(3);

        let mut queue = Queue::from_playlist(&playlist, false);

        assert!(!queue.is_empty());
        assert_eq!(queue.current(), Some(ids[0]));
        assert_eq!(queue.entries(), &ids);
        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.current(), Some(ids[1]));
        assert_eq!(queue.next(false), Some(ids[2]));
    }

    #[test]
    fn shuffle_enthält_alle_ids_genau_einmal() {
        let (playlist, ids) = make_playlist(10);

        let queue = Queue::from_playlist(&playlist, true);

        assert_eq!(queue.entries().len(), ids.len());
        let mut shuffled = queue.entries().to_vec();
        shuffled.sort();
        let mut expected = ids.clone();
        expected.sort();
        assert_eq!(shuffled, expected);
        assert!(queue.entries().contains(&queue.current().unwrap()));
    }

    #[test]
    fn from_playlist_at_ohne_shuffle_rotiert_ab_start_titel() {
        let (playlist, ids) = make_playlist(4);

        let mut queue = Queue::from_playlist_at(&playlist, false, 2);

        assert_eq!(queue.entries(), &[ids[2], ids[3], ids[0], ids[1]]);
        assert_eq!(queue.current(), Some(ids[2]));
        assert_eq!(queue.next(false), Some(ids[3]));
        assert_eq!(queue.next(false), Some(ids[0]));
    }

    #[test]
    fn from_playlist_at_mit_shuffle_stellt_start_titel_an_erster_stelle() {
        let (playlist, ids) = make_playlist(6);

        let mut queue = Queue::from_playlist_at(&playlist, true, 3);

        assert_eq!(queue.current(), Some(ids[3]));
        assert_eq!(queue.entries().len(), ids.len());
        assert_eq!(queue.entries()[0], ids[3]);
        let mut rest = queue.entries()[1..].to_vec();
        rest.sort();
        let mut expected: Vec<Uuid> = ids.iter().copied().filter(|id| *id != ids[3]).collect();
        expected.sort();
        assert_eq!(
            rest, expected,
            "remaining tracks exactly once, in some order"
        );
        // Advancing visits every remaining track before ending.
        let mut visited = vec![ids[3]];
        while let Some(id) = queue.next(false) {
            visited.push(id);
        }
        let mut sorted_visited = visited.clone();
        sorted_visited.sort();
        let mut sorted_ids = ids.clone();
        sorted_ids.sort();
        assert_eq!(sorted_visited, sorted_ids);
    }

    #[test]
    fn from_playlist_at_bei_null_und_außerhalb_des_bereichs() {
        let (playlist, ids) = make_playlist(3);

        assert_eq!(Queue::from_playlist_at(&playlist, false, 0).entries(), &ids);
        // Out-of-range clamps to the last track.
        assert_eq!(
            Queue::from_playlist_at(&playlist, false, 99).entries(),
            &[ids[2], ids[0], ids[1]]
        );
        let empty = Playlist::new("Leer");
        assert!(Queue::from_playlist_at(&empty, true, 0).is_empty());
    }

    #[test]
    fn momentaufnahme_ändert_sich_nicht_bei_späterer_playlist_änderung() {
        let (mut playlist, ids) = make_playlist(2);
        let queue = Queue::from_playlist(&playlist, false);

        playlist.remove(0);
        playlist.add(Track::from_path_fallback(Path::new("/music/Neu.mp3")));

        assert_eq!(queue.entries(), &ids);
        assert_eq!(queue.current(), Some(ids[0]));
    }

    #[test]
    fn repeat_one_auto_bleibt_bei_gleichem_titel() {
        let (playlist, ids) = make_playlist(3);
        let mut queue = Queue::from_playlist(&playlist, false);
        queue.repeat = Repeat::One;

        assert_eq!(queue.next(true), Some(ids[0]));
        assert_eq!(queue.current(), Some(ids[0]));
    }

    #[test]
    fn repeat_one_auto_am_ende_bleibt_bei_gleichem_titel() {
        let (playlist, ids) = make_playlist(2);
        let mut queue = Queue::from_playlist(&playlist, false);
        queue.repeat = Repeat::One;

        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.next(true), Some(ids[1]));
        assert_eq!(queue.current(), Some(ids[1]));
    }

    #[test]
    fn repeat_one_manuell_geht_zum_nächsten_titel() {
        let (playlist, ids) = make_playlist(3);
        let mut queue = Queue::from_playlist(&playlist, false);
        queue.repeat = Repeat::One;

        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.next(false), Some(ids[2]));
    }

    #[test]
    fn repeat_one_manuell_am_ende_gibt_none() {
        let (playlist, _ids) = make_playlist(2);
        let mut queue = Queue::from_playlist(&playlist, false);
        queue.repeat = Repeat::One;

        assert!(queue.next(false).is_some());
        assert_eq!(queue.next(false), None);
    }

    #[test]
    fn ende_und_repeat_aus_gibt_none_und_bleibt_am_letzten() {
        let (playlist, ids) = make_playlist(2);
        let mut queue = Queue::from_playlist(&playlist, false);

        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.next(false), None);
        assert_eq!(queue.current(), Some(ids[1]));
        assert_eq!(queue.next(true), None);
    }

    #[test]
    fn ende_und_repeat_all_kehrt_zum_ersten_zurück() {
        let (playlist, ids) = make_playlist(3);
        let mut queue = Queue::from_playlist(&playlist, false);
        queue.repeat = Repeat::All;

        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.next(false), Some(ids[2]));
        assert_eq!(queue.next(false), Some(ids[0]));
        assert_eq!(queue.current(), Some(ids[0]));
    }

    #[test]
    fn leere_playlist_gibt_bei_next_current_und_previous_none() {
        let playlist = Playlist::new("Leer");
        let mut queue = Queue::from_playlist(&playlist, false);

        assert!(queue.is_empty());
        assert_eq!(queue.current(), None);
        assert_eq!(queue.next(false), None);
        assert_eq!(queue.next(true), None);
        assert_eq!(queue.previous(1.0), None);
        assert_eq!(queue.previous(10.0), None);
    }

    #[test]
    fn previous_bei_4_sekunden_startet_gleichen_titel_neu() {
        let (playlist, ids) = make_playlist(3);
        let mut queue = Queue::from_playlist(&playlist, false);
        assert_eq!(queue.next(false), Some(ids[1]));

        assert_eq!(queue.previous(4.0), Some(ids[1]));
        assert_eq!(queue.current(), Some(ids[1]));
    }

    #[test]
    fn previous_bei_2_sekunden_geht_zum_vorherigen_titel() {
        let (playlist, ids) = make_playlist(3);
        let mut queue = Queue::from_playlist(&playlist, false);
        assert_eq!(queue.next(false), Some(ids[1]));
        assert_eq!(queue.next(false), Some(ids[2]));

        assert_eq!(queue.previous(2.0), Some(ids[1]));
        assert_eq!(queue.current(), Some(ids[1]));
    }

    #[test]
    fn previous_bei_genau_3_sekunden_geht_zum_vorherigen_titel() {
        let (playlist, ids) = make_playlist(2);
        let mut queue = Queue::from_playlist(&playlist, false);
        assert_eq!(queue.next(false), Some(ids[1]));

        assert_eq!(queue.previous(3.0), Some(ids[0]));
    }

    #[test]
    fn previous_am_anfang_startet_ersten_titel_neu() {
        let (playlist, ids) = make_playlist(2);
        let mut queue = Queue::from_playlist(&playlist, false);

        assert_eq!(queue.previous(1.0), Some(ids[0]));
        assert_eq!(queue.current(), Some(ids[0]));
    }
}
