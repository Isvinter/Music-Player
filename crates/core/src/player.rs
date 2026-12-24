//! Player facade: playback queue, engine and missing-file handling.
//!
//! [`Player`] ties a [`Queue`] snapshot to a playback engine. The engine
//! is behind the [`PlaybackEngine`] trait so tests can substitute a mock
//! and the GUI can use the real [`OutputEngine`] (a [`PlayerOutput`] with
//! its shared [`AudioSource`]); volume and equalizer settings go through
//! the engine's DSP chain.
//!
//! Missing files are skipped, never deleted: `play` uses
//! [`Playlist::missing_tracks`] for the snapshot it starts, and every
//! navigation checks whether the target file still exists. Engine errors
//! become a short `message` in [`PlayerState`] instead of a panic.
//! Automatic track changes are detected lazily in [`Player::state`] via
//! [`PlaybackEngine::is_finished`] (decoder at end of stream *and* ring
//! drained), not via `!is_playing()`, so the buffered tail of a track is
//! never cut off by starting the next one early.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use uuid::Uuid;

use crate::audio::{AudioSource, PlaySource};
use crate::equalizer::Equalizer;
use crate::output::{PlayerOutput, SpectrumHandle};
use crate::playlist::Playlist;
use crate::queue::{Queue, Repeat};
use crate::radio::RadioStation;
use crate::track::Track;

/// The audio chain the [`Player`] facade drives.
///
/// Implemented by [`OutputEngine`] for real playback and by a mock in
/// tests. `play`/`seek` return `io::Result` so failures (missing file,
/// undecodable data) can be reported as messages instead of panicking.
pub trait PlaybackEngine {
    /// Starts `source` (a file or a radio stream URL), replacing any
    /// current track.
    fn play(&mut self, source: &PlaySource) -> io::Result<()>;
    /// Pauses playback; no-op without a loaded track.
    fn pause(&mut self);
    /// Resumes a paused track; no-op without a loaded track.
    fn resume(&mut self);
    /// Stops playback and drops the current track.
    fn stop(&mut self);
    /// Seeks the current track to `seconds`.
    fn seek(&mut self, seconds: f64) -> io::Result<()>;
    /// Approximate playback position in seconds (`0.0` with no track).
    fn position(&self) -> f64;
    /// Duration of the current track in seconds, when known.
    fn duration_secs(&self) -> Option<f64>;
    /// Whether the engine is currently decoding.
    fn is_playing(&self) -> bool;
    /// Whether the user paused playback. Unlike `!is_playing()` this is
    /// `false` while connecting and in the buffered tail of a track.
    fn is_paused(&self) -> bool;
    /// Whether the current track has fully played out (decoder at end of
    /// stream *and* buffered samples drained). `false` with no track.
    fn is_finished(&self) -> bool;
    /// Whether the decoder has reached the end of the stream while
    /// buffered samples may still drain (`is_playing` already `false`,
    /// `is_finished` not yet `true`). `false` with no track and while
    /// paused. Callers polling lazily must keep polling in this phase,
    /// otherwise the automatic advance in [`Player::state`] never runs
    /// until the next input event.
    fn is_decoder_finished(&self) -> bool;
    /// Sets the volume; callers pass an already-clamped value.
    fn set_volume(&mut self, volume: f32);
    /// Replaces the equalizer.
    fn set_eq(&mut self, eq: &Equalizer);
    /// Whether a URL initial connect is in progress.
    fn is_connecting(&self) -> bool {
        false
    }
    /// Whether a URL decoder dropped and is reconnecting to the same URL.
    fn is_reconnecting(&self) -> bool {
        false
    }
    /// Whether URL connect/reconnect attempts were exhausted. Consumes
    /// the flag: a `true` result is reported exactly once.
    fn take_stream_failed(&self) -> bool {
        false
    }
    /// Whether the output device or its stream was lost and has to be
    /// rebuilt. Consumes the flag.
    fn take_output_failure(&self) -> bool {
        false
    }
    /// Reopens the output on the current default device.
    fn rebuild_output(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// Stops the output stream to save power; `play` and `resume` start
    /// it again.
    fn suspend_output(&mut self) {}
    /// Switches the FFT for [`PlaybackEngine::spectrum_snapshot`] on or
    /// off, so nothing is computed while no visualizer is visible.
    fn set_spectrum_enabled(&mut self, _enabled: bool) {}
    /// Shared access to the spectrum; stays empty for engines without one.
    fn spectrum_handle(&self) -> SpectrumHandle {
        SpectrumHandle::default()
    }
    /// Latest FFT spectrum, or an empty vector when the engine has none
    /// (e.g. a mock). Real engines return [`PlayerOutput::spectrum_snapshot`].
    fn spectrum_snapshot(&self) -> Vec<f32> {
        Vec::new()
    }
}

/// Real engine: a [`PlayerOutput`] plus the shared [`AudioSource`] the
/// output's callback drains. Driving the source handle returned by
/// [`PlayerOutput::audio_source`] keeps the decoder ring buffer shared
/// between the callback and the [`Player`].
pub struct OutputEngine {
    output: PlayerOutput,
    source: Arc<Mutex<AudioSource>>,
}

impl OutputEngine {
    /// Wraps `output`, attaching (and reusing) its shared audio source.
    pub fn new(output: PlayerOutput) -> OutputEngine {
        let source = output.audio_source();
        OutputEngine { output, source }
    }

    fn lock_source(&self) -> MutexGuard<'_, AudioSource> {
        // Poisoned locks only arise from a panic inside AudioSource; recover
        // the guard instead of propagating a panic through the facade.
        self.source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl PlaybackEngine for OutputEngine {
    fn play(&mut self, source: &PlaySource) -> io::Result<()> {
        self.output.wake();
        self.lock_source().play(source)
    }

    fn pause(&mut self) {
        self.lock_source().pause();
    }

    fn resume(&mut self) {
        self.output.wake();
        self.lock_source().resume();
    }

    fn stop(&mut self) {
        self.lock_source().stop();
    }

    fn seek(&mut self, seconds: f64) -> io::Result<()> {
        self.lock_source().seek(seconds)
    }

    fn position(&self) -> f64 {
        self.lock_source().position()
    }

    fn duration_secs(&self) -> Option<f64> {
        self.lock_source().duration_secs()
    }

    fn is_playing(&self) -> bool {
        self.lock_source().is_playing()
    }

    fn is_paused(&self) -> bool {
        self.lock_source().is_paused()
    }

    fn is_finished(&self) -> bool {
        self.lock_source().is_finished()
    }

    fn is_decoder_finished(&self) -> bool {
        self.lock_source().is_decoder_finished()
    }

    fn is_connecting(&self) -> bool {
        self.lock_source().is_connecting()
    }

    fn is_reconnecting(&self) -> bool {
        self.lock_source().is_reconnecting()
    }

    fn take_stream_failed(&self) -> bool {
        self.lock_source().take_stream_failed()
    }

    fn set_volume(&mut self, volume: f32) {
        self.output.set_volume(volume);
    }

    fn set_eq(&mut self, eq: &Equalizer) {
        self.output.set_eq(eq);
    }

    fn take_output_failure(&self) -> bool {
        self.output.take_failure()
    }

    fn rebuild_output(&mut self) -> io::Result<()> {
        self.output.rebuild()
    }

    fn suspend_output(&mut self) {
        self.output.suspend();
    }

    fn set_spectrum_enabled(&mut self, enabled: bool) {
        self.output.set_spectrum_enabled(enabled);
    }

    fn spectrum_handle(&self) -> SpectrumHandle {
        self.output.spectrum_handle()
    }

    fn spectrum_snapshot(&self) -> Vec<f32> {
        self.output.spectrum_snapshot()
    }
}

/// A non-fatal problem worth telling the user. [`fmt::Display`] gives an
/// English text; the iOS app words the variants itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerMessage {
    PlaylistEmpty,
    /// Tracks whose file is missing or could not be played.
    Skipped {
        titles: Vec<String>,
    },
    TrackFailed {
        title: String,
        reason: String,
    },
    SeekFailed {
        reason: String,
    },
    StationFailed {
        name: String,
        reason: String,
    },
    /// All connection attempts of a station failed.
    StationUnreachable {
        name: String,
    },
    OutputLost {
        reason: String,
    },
}

impl fmt::Display for PlayerMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlayerMessage::PlaylistEmpty => write!(f, "Playlist is empty"),
            PlayerMessage::Skipped { titles } => write!(
                f,
                "Skipped {} file(s) that could not be played: {}",
                titles.len(),
                titles.join(", ")
            ),
            PlayerMessage::TrackFailed { title, reason } => {
                write!(f, "Could not play {title}: {reason}")
            }
            PlayerMessage::SeekFailed { reason } => write!(f, "Seek failed: {reason}"),
            PlayerMessage::StationFailed { name, reason } => {
                write!(f, "Could not play station {name}: {reason}")
            }
            PlayerMessage::StationUnreachable { name } => {
                write!(f, "Could not reach station {name}")
            }
            PlayerMessage::OutputLost { reason } => write!(f, "Audio output lost: {reason}"),
        }
    }
}

/// Snapshot of what the GUI needs to render the transport state.
///
/// `message` carries the most recent non-fatal problem (skipped file,
/// engine error, empty playlist). It is consumed by the first
/// [`Player::state`] call that reports it, so stale warnings do not
/// linger.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub current_track: Option<Track>,
    /// Radio station currently playing, when in radio mode (no queue).
    pub current_station: Option<RadioStation>,
    /// Whether radio mode is active (`current_station.is_some()`).
    pub is_radio: bool,
    /// A URL initial connect is in progress (radio mode only).
    pub connecting: bool,
    /// A URL decoder dropped and is reconnecting (radio mode only).
    pub reconnecting: bool,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub playing: bool,
    /// A track or station is loaded and paused by the user. `playing` is
    /// also `false` while connecting or draining, so use this one to
    /// choose between a play and a pause button.
    pub paused: bool,
    /// A track is loaded, its decoder reached the end of the stream,
    /// but the buffered tail is still draining (`playing` is already
    /// `false`, `is_finished` not yet `true`). Callers must keep
    /// polling [`Player::state`] while this is `true`, otherwise the
    /// automatic advance never runs until the next input event.
    /// `false` when paused, so pausing keeps the GUI idle.
    pub draining: bool,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub message: Option<PlayerMessage>,
}

/// Facade over a playback engine: queue snapshot, transport controls,
/// volume/EQ forwarding and missing-file skipping.
pub struct Player {
    engine: Box<dyn PlaybackEngine>,
    queue: Queue,
    /// Snapshot of the tracks the queue refers to, taken at `play` time.
    tracks: Vec<Track>,
    /// Track the engine is currently loaded with, if any.
    current_track: Option<Track>,
    /// Radio station the engine is currently loaded with, if any.
    current_station: Option<RadioStation>,
    /// Snapshot of the station list the radio mode navigates through,
    /// taken at `play_station` time.
    station_snapshot: Vec<RadioStation>,
    /// Position of `current_station` within `station_snapshot`.
    station_position: usize,
    shuffle: bool,
    repeat: Repeat,
    volume: f32,
    message: Option<PlayerMessage>,
    /// The output was lost and could not be reopened yet.
    output_lost: bool,
}

impl Player {
    /// Creates a player driving `engine` (volume 1.0, shuffle off,
    /// repeat off).
    pub fn new(engine: impl PlaybackEngine + 'static) -> Player {
        Player {
            engine: Box::new(engine),
            queue: Queue::new(),
            tracks: Vec::new(),
            current_track: None,
            current_station: None,
            station_snapshot: Vec::new(),
            station_position: 0,
            shuffle: false,
            repeat: Repeat::Off,
            volume: 1.0,
            message: None,
            output_lost: false,
        }
    }

    /// Creates a player driving a real [`PlayerOutput`].
    pub fn with_output(output: PlayerOutput) -> Player {
        Player::new(OutputEngine::new(output))
    }

    /// Like [`Player::with_output`], but opens no audio stream until
    /// something is played. A missing device therefore only shows up as a
    /// message at that point, and every play tries again.
    pub fn with_deferred_output(sample_rate: u32, channels: u16) -> Player {
        let mut player = Player::with_output(PlayerOutput::deferred(sample_rate, channels));
        player.reset_output();
        player
    }

    /// Tells the player that the system discarded the output (iOS: media
    /// services were reset). Pauses; the next play or resume reopens it.
    pub fn reset_output(&mut self) {
        self.pause();
        self.output_lost = true;
    }

    /// Starts playback of `playlist` from a fresh queue snapshot (order
    /// and shuffle draw are fixed now; later playlist edits wait for
    /// the next `play`). Missing or unreadable tracks are skipped and
    /// reported in the next [`Player::state`]'s `message`.
    pub fn play(&mut self, playlist: &Playlist) {
        let queue = Queue::from_playlist(playlist, self.shuffle);
        self.start_from_queue(playlist, queue);
    }

    /// Starts playback of `playlist` at `start_index`, so the clicked
    /// track plays first and the remaining tracks follow in queue order
    /// (rotated playlist order without shuffle; a shuffled remainder
    /// with shuffle). See [`Queue::from_playlist_at`]. The stored
    /// playlist order is untouched — the queue is a snapshot. Missing
    /// or unreadable tracks are skipped as with [`Player::play`]; an
    /// out-of-range `start_index` clamps to the last track.
    pub fn play_from(&mut self, playlist: &Playlist, start_index: usize) {
        let queue = Queue::from_playlist_at(playlist, self.shuffle, start_index);
        self.start_from_queue(playlist, queue);
    }

    /// Starts playback of `station` in radio mode: no queue, navigation
    /// follows the order of `stations` (snapshotted now). An engine
    /// error clears the station and becomes a message; a URL that only
    /// fails asynchronously is reported by [`Player::state`] via
    /// [`PlaybackEngine::take_stream_failed`].
    pub fn play_station(&mut self, station: &RadioStation, stations: &[RadioStation]) {
        if self.output_lost && !self.restore_output() {
            return;
        }
        self.station_snapshot = stations.to_vec();
        self.station_position = stations
            .iter()
            .position(|candidate| candidate.id == station.id)
            .unwrap_or(0);
        self.current_track = None;
        self.queue = Queue::new();
        self.current_station = Some(station.clone());
        if let Err(error) = self.engine.play(&PlaySource::Url(station.url.clone())) {
            self.current_station = None;
            self.message = Some(PlayerMessage::StationFailed {
                name: station.name.clone(),
                reason: error.to_string(),
            });
        }
    }

    fn start_from_queue(&mut self, playlist: &Playlist, mut queue: Queue) {
        if self.output_lost && !self.restore_output() {
            return;
        }
        queue.repeat = self.repeat;
        self.queue = queue;
        self.tracks = playlist.tracks.clone();
        self.current_track = None;
        self.current_station = None;
        self.station_snapshot.clear();
        self.station_position = 0;
        if self.queue.is_empty() {
            self.engine.stop();
            self.message = Some(PlayerMessage::PlaylistEmpty);
            return;
        }
        let missing: HashSet<Uuid> = playlist
            .missing_tracks()
            .into_iter()
            .filter_map(|index| playlist.tracks.get(index).map(|track| track.id))
            .collect();
        if let Some(first) = self.queue.current() {
            self.start_playable(first, |queue| queue.next(false), &missing);
        }
    }

    /// Pauses the current track or station; no-op without either.
    pub fn pause(&mut self) {
        if self.current_track.is_some() || self.current_station.is_some() {
            self.engine.pause();
        }
    }

    /// Resumes the current track or station; no-op without either.
    pub fn resume(&mut self) {
        if (self.current_track.is_some() || self.current_station.is_some())
            && (!self.output_lost || self.restore_output())
        {
            self.engine.resume();
        }
    }

    /// Resumes when paused, pauses otherwise (also while connecting and
    /// in the buffered tail of a track); no-op without a loaded track
    /// or station.
    pub fn toggle(&mut self) {
        if self.current_track.is_none() && self.current_station.is_none() {
            return;
        }
        if self.engine.is_paused() {
            self.resume();
        } else {
            self.engine.pause();
        }
    }

    /// Manual advance: moves to the next track even under
    /// [`Repeat::One`]; stops at the end unless [`Repeat::All`] wraps.
    /// In radio mode moves to the next station in list order (shuffle
    /// and repeat do not apply) and stops at the end of the list.
    pub fn next(&mut self) {
        if self.current_station.is_some() {
            if self.station_position + 1 < self.station_snapshot.len() {
                let snapshot = self.station_snapshot.clone();
                let next_station = snapshot[self.station_position + 1].clone();
                self.play_station(&next_station, &snapshot);
            } else {
                self.stop_current();
                self.current_station = None;
            }
            return;
        }
        if self.current_track.is_none() || self.queue.is_empty() {
            return;
        }
        let Some(id) = self.queue.next(false) else {
            // End of queue (Repeat::Off / manual next under Repeat::One).
            self.stop_current();
            return;
        };
        self.start_playable(id, |queue| queue.next(false), &HashSet::new());
    }

    /// 3-second rule: more than 3 s into the track restarts it, otherwise
    /// moves to the previous track (first track restarts at position 0).
    /// In radio mode moves to the previous station in list order (no
    /// 3-second rule); at the first station restarts that station.
    pub fn previous(&mut self) {
        if let Some(current) = self.current_station.clone() {
            let snapshot = self.station_snapshot.clone();
            let target = if self.station_position > 0 {
                snapshot
                    .get(self.station_position - 1)
                    .cloned()
                    .unwrap_or_else(|| current.clone())
            } else {
                current
            };
            self.play_station(&target, &snapshot);
            return;
        }
        let Some(current) = self.current_track.clone() else {
            return;
        };
        let Some(id) = self.queue.previous(self.engine.position()) else {
            return;
        };
        if id == current.id {
            if !current.path.exists() {
                self.message = Some(PlayerMessage::Skipped {
                    titles: vec![current.title],
                });
                self.stop_current();
                return;
            }
            let path = current.path.clone();
            match self.engine.play(&PlaySource::File(path)) {
                Ok(()) => {
                    self.current_track = Some(current);
                    self.message = None;
                }
                Err(error) => {
                    self.message = Some(PlayerMessage::TrackFailed {
                        title: current.title,
                        reason: error.to_string(),
                    });
                    self.stop_current();
                }
            }
            return;
        }
        self.start_playable(id, |queue| queue.previous(0.0), &HashSet::new());
    }

    /// Seeks the current track; failures become a message, not a panic.
    pub fn seek(&mut self, seconds: f64) {
        if self.current_track.is_none() {
            return;
        }
        if let Err(error) = self.engine.seek(seconds) {
            self.message = Some(PlayerMessage::SeekFailed {
                reason: error.to_string(),
            });
        }
    }

    /// Sets the volume, clamped to `0.0..=1.0` (non-finite becomes `0.0`).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.engine.set_volume(self.volume);
    }

    /// Stores the shuffle preference; applied when a playlist is next
    /// played (the current snapshot is not reshuffled mid-playback).
    pub fn set_shuffle(&mut self, shuffle: bool) {
        self.shuffle = shuffle;
    }

    /// Sets the repeat mode, applied to the current queue immediately.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
        self.queue.repeat = repeat;
    }

    /// Forwards the equalizer to the engine's DSP chain.
    pub fn set_eq(&mut self, eq: &Equalizer) {
        self.engine.set_eq(eq);
    }

    /// Latest FFT spectrum from the engine (empty for engines without
    /// one, e.g. test mocks).
    pub fn spectrum_snapshot(&self) -> Vec<f32> {
        self.engine.spectrum_snapshot()
    }

    /// Handle for reading the spectrum from another thread.
    pub fn spectrum_handle(&self) -> SpectrumHandle {
        self.engine.spectrum_handle()
    }

    /// Current transport state. Polling `is_finished()` here advances
    /// automatically (repeat-one restarts, repeat-all wraps, repeat-off
    /// stops), so callers should invoke this while playing *and* while
    /// `draining` (decoder finished, buffered tail still playing out):
    /// `playing` is already `false` in the latter phase, so gating the
    /// poll on `playing` alone would freeze the advance until the next
    /// input event. `message` is consumed by the first call that
    /// reports it.
    pub fn state(&mut self) -> PlayerState {
        if self.engine.take_output_failure() {
            self.restore_output();
        }
        // A radio stream that exhausted its connect/reconnect attempts
        // is reported once and clears the station; file playback has no
        // current station, so the `current_track` guard keeps the
        // engine's flag from touching it.
        if self.engine.take_stream_failed() && self.current_track.is_none() {
            if let Some(station) = self.current_station.take() {
                self.engine.stop();
                self.message = Some(PlayerMessage::StationUnreachable { name: station.name });
            }
        }
        let advanced = self.advance_if_finished();
        let current_track = self.current_track.clone();
        let current_station = self.current_station.clone();
        let is_radio = current_station.is_some();
        let has_track = current_track.is_some();
        let playing = (has_track || current_station.is_some()) && self.engine.is_playing();
        // Only when no advance happened in this call can the current
        // track still be draining: an advance either started a fresh
        // track (decoder not finished) or stopped (no track). Checking
        // `is_finished` again here would race the audio thread draining
        // the ring between the two checks and could drop the polling.
        let draining = !advanced && has_track && !playing && self.engine.is_decoder_finished();
        PlayerState {
            current_track,
            current_station,
            is_radio,
            connecting: is_radio && self.engine.is_connecting(),
            reconnecting: is_radio && self.engine.is_reconnecting(),
            position_secs: if has_track || is_radio {
                self.engine.position()
            } else {
                0.0
            },
            duration_secs: if has_track {
                self.engine.duration_secs()
            } else {
                None
            },
            playing,
            paused: (has_track || is_radio) && self.engine.is_paused(),
            draining,
            volume: self.volume,
            shuffle: self.shuffle,
            repeat: self.repeat,
            message: self.message.take(),
        }
    }

    /// Automatic advance when the engine reports the track fully played
    /// out. `queue.next(true)` honours Repeat::One (restart) and
    /// Repeat::All (wrap); `None` means the queue ended. Returns
    /// whether an advance (start or stop) happened in this call.
    fn advance_if_finished(&mut self) -> bool {
        if self.current_station.is_some()
            || self.current_track.is_none()
            || !self.engine.is_finished()
        {
            return false;
        }
        let Some(id) = self.queue.next(true) else {
            self.stop_current();
            return true;
        };
        self.start_playable(id, |queue| queue.next(true), &HashSet::new());
        true
    }

    /// Stops the output stream while nothing plays, to save power. No-op
    /// during playback; playing or resuming starts the stream again.
    pub fn suspend_output(&mut self) {
        let loaded = self.current_track.is_some() || self.current_station.is_some();
        if !loaded || self.engine.is_paused() {
            self.engine.suspend_output();
        }
    }

    /// Switches the FFT behind [`Player::spectrum_snapshot`] on or off.
    pub fn set_spectrum_enabled(&mut self, enabled: bool) {
        self.engine.set_spectrum_enabled(enabled);
    }

    /// Reopens a lost output. On failure playback pauses with a message;
    /// the next resume or play tries again. Returns whether it worked.
    fn restore_output(&mut self) -> bool {
        self.output_lost = match self.engine.rebuild_output() {
            Ok(()) => false,
            Err(error) => {
                self.engine.pause();
                self.message = Some(PlayerMessage::OutputLost {
                    reason: error.to_string(),
                });
                true
            }
        };
        !self.output_lost
    }

    fn stop_current(&mut self) {
        self.engine.stop();
        self.current_track = None;
    }

    /// Tries to start `id`, skipping missing files and engine failures
    /// by stepping with `step` (at most one attempt per queue entry).
    /// Sets `current_track` and `message` on the outcome. Returns
    /// whether a track was started.
    fn start_playable(
        &mut self,
        mut id: Uuid,
        step: fn(&mut Queue) -> Option<Uuid>,
        missing: &HashSet<Uuid>,
    ) -> bool {
        let mut skipped: Vec<String> = Vec::new();
        let mut attempted: HashSet<Uuid> = HashSet::new();
        for _ in 0..self.queue.entries().len() {
            // Steps can return the same id repeatedly (Repeat::One, or
            // previous(0.0) at the first track); try each id at most once
            // so attempts and the skipped-titles message stay deduplicated.
            if !attempted.insert(id) {
                break;
            }
            let Some(track) = self.tracks.iter().find(|track| track.id == id).cloned() else {
                self.stop_current();
                return false;
            };
            if missing.contains(&id) || !track.path.exists() {
                skipped.push(track.title.clone());
            } else {
                match self.engine.play(&PlaySource::File(track.path.clone())) {
                    Ok(()) => {
                        self.current_track = Some(track);
                        self.report_skipped(skipped);
                        return true;
                    }
                    Err(_) => {
                        skipped.push(track.title.clone());
                    }
                }
            }
            let Some(next_id) = step(&mut self.queue) else {
                break;
            };
            id = next_id;
        }
        self.stop_current();
        self.report_skipped(skipped);
        false
    }

    /// Turns skipped tracks into a message; clears any previous message
    /// when nothing was skipped.
    fn report_skipped(&mut self, skipped: Vec<String>) {
        self.message = if skipped.is_empty() {
            None
        } else {
            Some(PlayerMessage::Skipped { titles: skipped })
        };
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::equalizer::Equalizer;
    use crate::playlist::Playlist;
    use crate::queue::Repeat;
    use crate::track::Track;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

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
            "mp3_player_player_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }

    fn existing_file(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"not decoded by the mock").expect("fixture should be writable");
        path
    }

    fn track_at(path: &Path) -> Track {
        Track::from_path_fallback(path)
    }

    fn file_sources(paths: Vec<PathBuf>) -> Vec<PlaySource> {
        paths.into_iter().map(PlaySource::File).collect()
    }

    fn station(name: &str, url: &str) -> RadioStation {
        RadioStation::new(name.to_owned(), url.to_owned(), None)
    }

    /// Shared mock state, inspected by tests through the handle they keep.
    #[derive(Debug)]
    struct MockInner {
        played: Vec<PlaySource>,
        attempts: Vec<PlaySource>,
        fail_paths: HashSet<PathBuf>,
        fail_urls: HashSet<String>,
        connecting: bool,
        reconnecting: bool,
        stream_failed: bool,
        playing: bool,
        loaded: bool,
        /// Decoder reached end of stream, ring may still hold samples.
        decoder_finished: bool,
        /// Ring fully drained after end of stream.
        finished: bool,
        paused: bool,
        position: f64,
        duration: Option<f64>,
        volume: f32,
        eq_gains: Option<[f32; 10]>,
        fail_seek: bool,
        stops: usize,
        output_failed: bool,
        fail_rebuild: bool,
        rebuilds: usize,
        suspended: bool,
    }

    impl MockInner {
        fn new() -> MockInner {
            MockInner {
                played: Vec::new(),
                attempts: Vec::new(),
                fail_paths: HashSet::new(),
                fail_urls: HashSet::new(),
                connecting: false,
                reconnecting: false,
                stream_failed: false,
                playing: false,
                loaded: false,
                decoder_finished: false,
                finished: false,
                paused: false,
                position: 0.0,
                duration: Some(180.0),
                volume: 1.0,
                eq_gains: None,
                fail_seek: false,
                stops: 0,
                output_failed: false,
                fail_rebuild: false,
                rebuilds: 0,
                suspended: false,
            }
        }
    }

    struct MockEngine {
        state: Arc<Mutex<MockInner>>,
    }

    fn mock_engine() -> (MockEngine, Arc<Mutex<MockInner>>) {
        let state = Arc::new(Mutex::new(MockInner::new()));
        (
            MockEngine {
                state: Arc::clone(&state),
            },
            state,
        )
    }

    fn lock(state: &Arc<Mutex<MockInner>>) -> std::sync::MutexGuard<'_, MockInner> {
        state.lock().unwrap()
    }

    fn mark_finished(state: &Arc<Mutex<MockInner>>) {
        let mut inner = lock(state);
        inner.decoder_finished = true;
        inner.finished = true;
        inner.playing = false;
    }

    /// Decoder at end of stream but buffered samples still draining:
    /// `is_playing` already false, `is_finished` not yet true.
    fn mark_decoder_finished(state: &Arc<Mutex<MockInner>>) {
        let mut inner = lock(state);
        inner.decoder_finished = true;
        inner.playing = false;
    }

    impl super::PlaybackEngine for MockEngine {
        fn play(&mut self, source: &PlaySource) -> io::Result<()> {
            let mut inner = lock(&self.state);
            inner.attempts.push(source.clone());
            match source {
                PlaySource::File(path) => {
                    if inner.fail_paths.contains(path) {
                        inner.playing = false;
                        inner.loaded = false;
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "mock engine cannot play this file",
                        ));
                    }
                }
                PlaySource::Url(url) => {
                    // URL connect is asynchronous in the real engine:
                    // `play` accepts the request and the failure surfaces
                    // later via `take_stream_failed`.
                    if inner.fail_urls.contains(url) {
                        inner.played.push(source.clone());
                        inner.playing = true;
                        inner.loaded = true;
                        inner.decoder_finished = false;
                        inner.finished = false;
                        inner.paused = false;
                        inner.position = 0.0;
                        inner.stream_failed = true;
                        return Ok(());
                    }
                }
            }
            inner.played.push(source.clone());
            inner.playing = true;
            inner.loaded = true;
            inner.decoder_finished = false;
            inner.finished = false;
            inner.paused = false;
            inner.position = 0.0;
            inner.connecting = false;
            inner.reconnecting = false;
            inner.stream_failed = false;
            Ok(())
        }

        fn pause(&mut self) {
            let mut inner = lock(&self.state);
            if inner.loaded {
                inner.playing = false;
                inner.paused = true;
            }
        }

        fn resume(&mut self) {
            let mut inner = lock(&self.state);
            if inner.loaded {
                inner.playing = true;
                inner.paused = false;
            }
        }

        fn stop(&mut self) {
            let mut inner = lock(&self.state);
            inner.playing = false;
            inner.loaded = false;
            inner.decoder_finished = false;
            inner.finished = false;
            inner.paused = false;
            inner.position = 0.0;
            inner.connecting = false;
            inner.reconnecting = false;
            inner.stream_failed = false;
            inner.stops += 1;
        }

        fn seek(&mut self, seconds: f64) -> io::Result<()> {
            let mut inner = lock(&self.state);
            if inner.fail_seek || !inner.loaded {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "mock seek failed",
                ));
            }
            inner.position = seconds.max(0.0);
            Ok(())
        }

        fn position(&self) -> f64 {
            let inner = lock(&self.state);
            if inner.loaded {
                inner.position
            } else {
                0.0
            }
        }

        fn duration_secs(&self) -> Option<f64> {
            let inner = lock(&self.state);
            if inner.loaded {
                inner.duration
            } else {
                None
            }
        }

        fn is_playing(&self) -> bool {
            lock(&self.state).playing
        }

        fn is_paused(&self) -> bool {
            lock(&self.state).paused
        }

        fn is_finished(&self) -> bool {
            let inner = lock(&self.state);
            inner.finished && inner.loaded
        }

        fn is_decoder_finished(&self) -> bool {
            let inner = lock(&self.state);
            inner.decoder_finished && inner.loaded && !inner.paused
        }

        fn is_connecting(&self) -> bool {
            lock(&self.state).connecting
        }

        fn is_reconnecting(&self) -> bool {
            lock(&self.state).reconnecting
        }

        fn take_stream_failed(&self) -> bool {
            let mut inner = lock(&self.state);
            let failed = inner.stream_failed;
            inner.stream_failed = false;
            failed
        }

        fn take_output_failure(&self) -> bool {
            std::mem::take(&mut lock(&self.state).output_failed)
        }

        fn rebuild_output(&mut self) -> io::Result<()> {
            let mut inner = lock(&self.state);
            inner.rebuilds += 1;
            if inner.fail_rebuild {
                return Err(io::Error::other("mock: no device"));
            }
            Ok(())
        }

        fn suspend_output(&mut self) {
            lock(&self.state).suspended = true;
        }

        fn set_volume(&mut self, volume: f32) {
            lock(&self.state).volume = volume;
        }

        fn set_eq(&mut self, eq: &Equalizer) {
            lock(&self.state).eq_gains = Some(eq.gains_db);
        }
    }

    #[test]
    fn play_ueberspringt_fehlenden_ersten_eintrag_und_startet_zweiten() {
        let dir = temp_dir();
        let missing = dir.path.join("Gone.mp3");
        let present = existing_file(&dir.path, "Present.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&missing));
        playlist.add(track_at(&present));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);

        assert_eq!(lock(&state).played, file_sources(vec![present.clone()]));
        let snapshot = player.state();
        assert_eq!(
            snapshot.current_track.as_ref().map(|t| t.path.clone()),
            Some(present)
        );
        assert!(snapshot.playing);
        assert!(
            snapshot
                .message
                .as_ref()
                .map(ToString::to_string)
                .is_some_and(|m| m.contains("Gone")),
            "missing track should be reported in message: {snapshot:?}"
        );
    }

    #[test]
    fn next_manuell_bei_repeat_one_geht_zum_naechsten_titel() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.set_repeat(Repeat::One);
        player.next();

        assert_eq!(
            lock(&state).played,
            file_sources(vec![first, second]),
            "manual next must not repeat the current track"
        );
        assert_eq!(player.state().current_track.unwrap().title, "Second");
    }

    #[test]
    fn state_spiegelt_position_und_lautstaerke() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Song.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.set_volume(0.3);
        player.seek(12.5);

        let snapshot = player.state();
        assert_eq!(snapshot.position_secs, 12.5);
        assert_eq!(snapshot.duration_secs, Some(180.0));
        assert_eq!(snapshot.volume, 0.3);
        assert!(snapshot.playing);
        assert_eq!(lock(&state).volume, 0.3);
    }

    #[test]
    fn play_auf_leerer_playlist_startet_nichts_und_meldet_sich() {
        let playlist = Playlist::new("Leer");
        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);

        player.play(&playlist);

        assert!(lock(&state).played.is_empty());
        let snapshot = player.state();
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(snapshot.message.is_some());
    }

    #[test]
    fn play_from_ohne_shuffle_startet_beim_geklickten_und_rotiert_weiter() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let third = existing_file(&dir.path, "Third.mp3");
        let fourth = existing_file(&dir.path, "Fourth.mp3");
        let mut playlist = Playlist::new("Test");
        for path in [&first, &second, &third, &fourth] {
            playlist.add(track_at(path));
        }

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_from(&playlist, 2);

        assert_eq!(lock(&state).played, file_sources(vec![third.clone()]));
        assert_eq!(player.state().current_track.unwrap().title, "Third");

        // Remaining tracks follow in playlist order, wrapping around.
        player.next();
        assert_eq!(player.state().current_track.unwrap().title, "Fourth");
        player.next();
        assert_eq!(player.state().current_track.unwrap().title, "First");
        player.next();
        assert_eq!(player.state().current_track.unwrap().title, "Second");
        assert_eq!(
            lock(&state).played,
            file_sources(vec![third, fourth, first, second]),
            "clicked track first, then rotated queue order"
        );
        // The stored playlist order is untouched.
        let titles: Vec<&str> = playlist.tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["First", "Second", "Third", "Fourth"]);
    }

    #[test]
    fn play_from_mit_shuffle_spielt_geklickten_titel_zuerst() {
        let dir = temp_dir();
        let mut paths = Vec::new();
        let mut playlist = Playlist::new("Test");
        for name in ["One.mp3", "Two.mp3", "Three.mp3", "Four.mp3", "Five.mp3"] {
            let path = existing_file(&dir.path, name);
            paths.push(path.clone());
            playlist.add(track_at(&path));
        }

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.set_shuffle(true);
        player.play_from(&playlist, 2);

        assert_eq!(
            lock(&state).played,
            file_sources(vec![paths[2].clone()]),
            "clicked track must play first even with shuffle on"
        );
        assert_eq!(player.state().current_track.unwrap().title, "Three");

        // Advancing visits every remaining track exactly once, then stops.
        let mut visited = vec![paths[2].clone()];
        while player.state().current_track.is_some() {
            player.next();
            if let Some(current) = &player.state().current_track {
                visited.push(current.path.clone());
            }
        }
        assert_eq!(
            visited.len(),
            paths.len(),
            "all tracks played once: {visited:?}"
        );
        let mut sorted_visited = visited.clone();
        sorted_visited.sort();
        let mut sorted_paths = paths.clone();
        sorted_paths.sort();
        assert_eq!(sorted_visited, sorted_paths);
        assert_eq!(
            lock(&state).played.len(),
            paths.len(),
            "mock saw each track exactly once"
        );
    }

    #[test]
    fn play_from_ohne_shuffle_überspringt_fehlenden_start_titel() {
        let dir = temp_dir();
        let missing = dir.path.join("Gone.mp3");
        let present = existing_file(&dir.path, "Present.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&missing));
        playlist.add(track_at(&present));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_from(&playlist, 0);

        assert_eq!(lock(&state).played, file_sources(vec![present.clone()]));
        assert_eq!(player.state().current_track.unwrap().path, present);
    }

    #[test]
    fn play_mit_nur_fehlenden_dateien_startet_nichts() {
        let dir = temp_dir();
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&dir.path.join("One.mp3")));
        playlist.add(track_at(&dir.path.join("Two.mp3")));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);

        assert!(lock(&state).played.is_empty());
        let snapshot = player.state();
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(snapshot.message.is_some());
    }

    #[test]
    fn engine_fehler_beim_start_ueberspringt_und_meldet() {
        let dir = temp_dir();
        let broken = existing_file(&dir.path, "Broken.mp3");
        let good = existing_file(&dir.path, "Good.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&broken));
        playlist.add(track_at(&good));

        let (engine, state) = mock_engine();
        lock(&state).fail_paths.insert(broken.clone());
        let mut player = Player::new(engine);
        player.play(&playlist);

        assert_eq!(lock(&state).played, file_sources(vec![good.clone()]));
        let snapshot = player.state();
        assert_eq!(
            snapshot.current_track.as_ref().map(|t| t.path.clone()),
            Some(good)
        );
        assert!(
            snapshot
                .message
                .as_ref()
                .map(ToString::to_string)
                .is_some_and(|m| m.contains("Broken")),
            "engine failure should be reported: {snapshot:?}"
        );
    }

    #[test]
    fn automatischer_uebergang_bei_repeat_one_startet_gleichen_titel_neu() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.set_repeat(Repeat::One);
        mark_finished(&state);

        let snapshot = player.state();

        assert_eq!(
            lock(&state).played,
            file_sources(vec![first.clone(), first])
        );
        assert_eq!(snapshot.current_track.unwrap().title, "First");
        assert!(snapshot.playing);
    }

    #[test]
    fn automatischer_uebergang_bei_repeat_aus_geht_weiter_und_stoppt_am_ende() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);

        mark_finished(&state);
        assert_eq!(player.state().current_track.unwrap().title, "Second");

        mark_finished(&state);
        let snapshot = player.state();
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert_eq!(lock(&state).played, file_sources(vec![first, second]));
    }

    #[test]
    fn state_meldet_draining_waehrend_des_auslaufenden_schwanzes_und_geht_dann_weiter() {
        // Regression: `playing` geht false, sobald der Decoder am
        // Stream-Ende ist, waehrend der Ringpuffer noch entleert wird.
        // Die GUI darf in dieser Phase nicht auf Repaints verzichten,
        // sonst wird `state()` nie wieder aufgerufen und der naechste
        // Titel startet erst bei der naechsten Eingabe.
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        assert!(player.state().playing);
        assert!(!player.state().draining);

        mark_decoder_finished(&state);
        let snapshot = player.state();
        assert_eq!(snapshot.current_track.unwrap().title, "First");
        assert!(!snapshot.playing);
        assert!(
            snapshot.draining,
            "draining tail must keep the GUI polling so the advance happens without input"
        );

        mark_finished(&state);
        let snapshot = player.state();
        assert_eq!(snapshot.current_track.unwrap().title, "Second");
        assert!(snapshot.playing);
        assert!(!snapshot.draining);
    }

    #[test]
    fn state_meldet_kein_draining_wenn_pausiert() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Song.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, _state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.pause();

        let snapshot = player.state();
        assert_eq!(snapshot.current_track.unwrap().title, "Song");
        assert!(!snapshot.playing);
        assert!(
            !snapshot.draining,
            "a paused track must not keep the GUI repainting"
        );
    }

    #[test]
    fn previous_bei_mehr_als_3_sekunden_startet_gleichen_titel_neu() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.next();
        player.seek(4.0);
        player.previous();

        assert_eq!(
            lock(&state).played,
            file_sources(vec![first, second.clone(), second])
        );
        assert_eq!(player.state().current_track.unwrap().title, "Second");
    }

    #[test]
    fn previous_bei_weniger_als_3_sekunden_geht_zum_vorherigen_titel() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.next();
        player.seek(2.0);
        player.previous();

        assert_eq!(
            lock(&state).played,
            file_sources(vec![first.clone(), second, first])
        );
        assert_eq!(player.state().current_track.unwrap().title, "First");
    }

    #[test]
    fn previous_am_anfang_startet_ersten_titel_neu() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.previous();

        assert_eq!(
            lock(&state).played,
            file_sources(vec![first.clone(), first])
        );
        assert_eq!(player.state().current_track.unwrap().title, "First");
    }

    #[test]
    fn next_ueberspringt_datei_die_waehrend_der_wiedergabe_geloescht_wurde() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let third = existing_file(&dir.path, "Third.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));
        playlist.add(track_at(&third));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        std::fs::remove_file(&second).expect("second should be deletable");
        player.next();

        assert_eq!(lock(&state).played, file_sources(vec![first, third]));
        let snapshot = player.state();
        assert_eq!(snapshot.current_track.as_ref().unwrap().title, "Third");
        assert!(
            snapshot
                .message
                .as_ref()
                .map(ToString::to_string)
                .is_some_and(|m| m.contains("Second")),
            "deleted track should be reported: {snapshot:?}"
        );
    }

    #[test]
    fn automatischer_uebergang_bei_repeat_one_versucht_titel_nur_einmal() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.set_repeat(Repeat::One);
        mark_finished(&state);
        // The restart target fails now; queue.next(true) returns the same
        // id repeatedly under Repeat::One, so it must be tried once only.
        lock(&state).fail_paths.insert(first.clone());

        let snapshot = player.state();

        assert_eq!(
            lock(&state)
                .attempts
                .iter()
                .filter(|source| **source == PlaySource::File(first.clone()))
                .count(),
            2,
            "initial play plus exactly one restart attempt"
        );
        assert_eq!(lock(&state).played, file_sources(vec![first]));
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).stops >= 1);
        let message = snapshot
            .message
            .expect("failed restart should be reported")
            .to_string();
        assert!(
            message.contains("Skipped 1") && message.matches("First").count() == 1,
            "skipped title must appear exactly once: {message}"
        );
    }

    #[test]
    fn previous_zum_ersten_titel_versucht_fehlende_datei_nur_einmal() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.next();
        std::fs::remove_file(&first).expect("first should be deletable");
        // queue.previous(0.0) at the first track returns the same id
        // repeatedly; the missing file must be attempted only once.
        player.previous();

        let snapshot = player.state();
        assert_eq!(
            lock(&state).attempts,
            file_sources(vec![first.clone(), second.clone()])
        );
        assert_eq!(
            lock(&state).played,
            file_sources(vec![first.clone(), second])
        );
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).stops >= 1);
        let message = snapshot
            .message
            .expect("missing file should be reported")
            .to_string();
        assert!(
            message.matches("First").count() == 1,
            "skipped title must appear exactly once: {message}"
        );
    }

    #[test]
    fn previous_neustart_bei_geloeschter_datei_vermeidet_engine_aufruf_und_stoppt() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.seek(4.0);
        std::fs::remove_file(&first).expect("first should be deletable");
        player.previous();

        let snapshot = player.state();
        assert_eq!(
            lock(&state).attempts,
            file_sources(vec![first.clone()]),
            "restart must check existence before calling the engine"
        );
        assert_eq!(lock(&state).played, file_sources(vec![first]));
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).stops >= 1);
        assert!(
            snapshot
                .message
                .as_ref()
                .map(ToString::to_string)
                .is_some_and(|m| m.contains("First")),
            "deleted restart target should be reported: {snapshot:?}"
        );
    }

    #[test]
    fn previous_neustart_bei_engine_fehler_stoppt_die_engine() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.seek(4.0);
        lock(&state).fail_paths.insert(first.clone());
        player.previous();

        let snapshot = player.state();
        assert_eq!(
            lock(&state).attempts,
            file_sources(vec![first.clone(), first])
        );
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).stops >= 1);
        assert!(
            snapshot
                .message
                .as_ref()
                .map(ToString::to_string)
                .is_some_and(|m| m.contains("First")),
            "engine failure on restart should be reported: {snapshot:?}"
        );
    }

    #[test]
    fn pause_resume_und_toggle_steuern_die_engine() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Song.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, _state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        assert!(player.state().playing);

        player.pause();
        assert!(!player.state().playing);

        player.resume();
        assert!(player.state().playing);

        player.toggle();
        assert!(!player.state().playing);

        player.toggle();
        assert!(player.state().playing);
    }

    #[test]
    fn next_am_ende_stoppt_bei_repeat_aus() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Only.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        player.next();

        let snapshot = player.state();
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).stops >= 1);
    }

    #[test]
    fn set_shuffle_und_repeat_werden_im_state_gespiegelt() {
        let (engine, _state) = mock_engine();
        let mut player = Player::new(engine);

        player.set_shuffle(true);
        player.set_repeat(Repeat::All);

        let snapshot = player.state();
        assert!(snapshot.shuffle);
        assert_eq!(snapshot.repeat, Repeat::All);
        assert_eq!(snapshot.current_track, None);
        assert_eq!(snapshot.position_secs, 0.0);
        assert_eq!(snapshot.duration_secs, None);
        assert_eq!(snapshot.volume, 1.0);
    }

    #[test]
    fn set_volume_klammert_und_set_eq_leitet_weiter() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Song.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);

        player.set_volume(1.5);
        assert_eq!(player.state().volume, 1.0);
        assert_eq!(lock(&state).volume, 1.0);

        player.set_volume(f32::NAN);
        assert_eq!(player.state().volume, 0.0);

        let mut eq = Equalizer::new(44_100);
        eq.set_gain(3, 6.0);
        player.set_eq(&eq);
        assert_eq!(lock(&state).eq_gains, Some(eq.gains_db));
    }

    #[test]
    fn momentaufnahme_ignoriert_spaetere_playlist_aenderungen() {
        let dir = temp_dir();
        let first = existing_file(&dir.path, "First.mp3");
        let second = existing_file(&dir.path, "Second.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&first));
        playlist.add(track_at(&second));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        playlist.remove(0);
        playlist.add(track_at(&existing_file(&dir.path, "New.mp3")));

        player.next();

        assert_eq!(lock(&state).played, file_sources(vec![first, second]));
    }

    #[test]
    fn seek_fehler_wird_als_meldung_weitergereicht() {
        let dir = temp_dir();
        let track = existing_file(&dir.path, "Song.mp3");
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&track));

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        lock(&state).fail_seek = true;
        player.seek(10.0);

        assert!(
            player.state().message.is_some(),
            "seek error should surface as a message, not a panic"
        );
    }

    #[test]
    fn steuern_ohne_titel_ist_kein_absturz() {
        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);

        player.pause();
        player.resume();
        player.toggle();
        player.next();
        player.previous();
        player.seek(5.0);
        player.set_volume(0.5);
        player.set_shuffle(true);

        let snapshot = player.state();
        assert_eq!(snapshot.current_track, None);
        assert!(!snapshot.playing);
        assert!(lock(&state).played.is_empty());
    }

    #[test]
    fn play_station_setzt_radio_modus_und_state() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let station_b = station("Sender B", "http://example.com/b.mp3");
        let stations = vec![station_a.clone(), station_b.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);

        let snapshot = player.state();
        assert_eq!(
            snapshot.current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
        assert!(snapshot.is_radio);
        assert_eq!(snapshot.current_track, None);
        assert_eq!(snapshot.duration_secs, None);
        assert_eq!(
            lock(&state).played,
            vec![PlaySource::Url(station_a.url.clone())]
        );
        assert!(!snapshot.connecting);
        assert!(!snapshot.reconnecting);

        lock(&state).connecting = true;
        lock(&state).reconnecting = true;
        let snapshot = player.state();
        assert!(snapshot.connecting);
        assert!(snapshot.reconnecting);
    }

    #[test]
    fn state_spiegelt_position_im_radio_modus() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let stations = vec![station_a.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        lock(&state).position = 47.5;

        let snapshot = player.state();
        assert_eq!(
            snapshot.current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
        assert!(snapshot.is_radio);
        assert_eq!(snapshot.position_secs, 47.5);
        assert_eq!(snapshot.duration_secs, None);
    }

    #[test]
    fn next_und_previous_wechseln_den_sender_in_listenreihenfolge() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let station_b = station("Sender B", "http://example.com/b.mp3");
        let station_c = station("Sender C", "http://example.com/c.mp3");
        let stations = vec![station_a.clone(), station_b.clone(), station_c.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);

        player.next();
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_b.id)
        );
        player.next();
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_c.id)
        );
        player.next();
        let snapshot = player.state();
        assert_eq!(snapshot.current_station, None);
        assert!(!snapshot.is_radio);
        assert!(lock(&state).stops >= 1);

        // previous() at the first station restarts that station.
        player.play_station(&station_a, &stations);
        player.previous();
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
        assert_eq!(
            lock(&state).played,
            vec![
                PlaySource::Url(station_a.url.clone()),
                PlaySource::Url(station_b.url.clone()),
                PlaySource::Url(station_c.url.clone()),
                PlaySource::Url(station_a.url.clone()),
                PlaySource::Url(station_a.url.clone()),
            ]
        );
    }

    #[test]
    fn next_zu_unerreichbarem_sender_stoppt_und_meldet() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let station_b = station("Sender B", "http://example.com/b.mp3");
        let station_c = station("Sender C", "http://example.com/c.mp3");
        let stations = vec![station_a.clone(), station_b.clone(), station_c.clone()];

        let (engine, state) = mock_engine();
        lock(&state).fail_urls.insert(station_b.url.clone());
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        player.next();

        let snapshot = player.state();
        assert_eq!(snapshot.current_station, None);
        assert!(!snapshot.is_radio);
        let message = snapshot
            .message
            .expect("unreachable station should be reported")
            .to_string();
        assert!(
            message.contains("Sender B") && message.contains("Could not reach"),
            "message should name the unreachable station: {message}"
        );
        // No skipping ahead to the next station.
        assert_eq!(
            lock(&state).played,
            vec![
                PlaySource::Url(station_a.url.clone()),
                PlaySource::Url(station_b.url.clone()),
            ]
        );
    }

    #[test]
    fn automatischer_uebergang_greift_im_radio_modus_nicht() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let stations = vec![station_a.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        mark_finished(&state);

        let snapshot = player.state();
        assert_eq!(
            snapshot.current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
        assert!(snapshot.is_radio);
        assert_eq!(lock(&state).played.len(), 1);
    }

    #[test]
    fn stream_failed_waehrend_des_laufens_raeumt_sender_ab_und_meldet() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let stations = vec![station_a.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        lock(&state).stream_failed = true;

        let snapshot = player.state();
        assert_eq!(snapshot.current_station, None);
        assert!(!snapshot.is_radio);
        let message = snapshot
            .message
            .expect("stream failure should be reported")
            .to_string();
        assert!(
            message.contains("Sender A") && message.contains("Could not reach"),
            "message should name the failed station: {message}"
        );
        assert!(lock(&state).stops >= 1);

        // The failure is reported exactly once.
        let snapshot = player.state();
        assert_eq!(snapshot.message, None);
        assert_eq!(snapshot.current_station, None);
    }

    #[test]
    fn shuffle_und_repeat_wirken_im_radio_modus_nicht() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let station_b = station("Sender B", "http://example.com/b.mp3");
        let station_c = station("Sender C", "http://example.com/c.mp3");
        let stations = vec![station_a.clone(), station_b.clone(), station_c.clone()];

        let (engine, _state) = mock_engine();
        let mut player = Player::new(engine);
        player.set_shuffle(true);
        player.set_repeat(Repeat::All);
        player.play_station(&station_a, &stations);

        player.next();
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_b.id)
        );
        player.next();
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_c.id)
        );
        // Repeat::All must not wrap to the first station.
        player.next();
        assert_eq!(player.state().current_station, None);
    }

    #[test]
    fn pause_und_resume_wirken_im_radio_modus() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let stations = vec![station_a.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        assert!(player.state().playing);

        player.pause();
        assert!(!lock(&state).playing);
        assert!(lock(&state).paused);
        let snapshot = player.state();
        assert!(!snapshot.playing);
        assert_eq!(
            snapshot.current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );

        player.resume();
        assert!(lock(&state).playing);
        assert!(!lock(&state).paused);
        assert!(player.state().playing);
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
    }

    #[test]
    fn toggle_wechselt_im_radio_modus() {
        let station_a = station("Sender A", "http://example.com/a.mp3");
        let stations = vec![station_a.clone()];

        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play_station(&station_a, &stations);
        assert!(player.state().playing);

        player.toggle();
        assert!(!lock(&state).playing);
        assert!(lock(&state).paused);
        assert!(!player.state().playing);

        player.toggle();
        assert!(lock(&state).playing);
        assert!(!lock(&state).paused);
        assert!(player.state().playing);
        assert_eq!(
            player.state().current_station.as_ref().map(|s| s.id),
            Some(station_a.id)
        );
    }

    #[test]
    fn toggle_pausiert_auch_im_ausklingenden_titelende() {
        let dir = temp_dir();
        let mut playlist = Playlist::new("Test");
        playlist.add(track_at(&existing_file(&dir.path, "A.mp3")));
        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        player.play(&playlist);
        mark_decoder_finished(&state);

        player.toggle();

        assert!(lock(&state).paused, "toggle in the tail must pause");
    }

    #[test]
    fn toggle_beim_verbinden_pausiert() {
        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        let radio = station("A", "http://a");
        player.play_station(&radio, std::slice::from_ref(&radio));
        {
            let mut inner = lock(&state);
            inner.connecting = true;
            inner.playing = false;
        }

        player.toggle();
        assert!(lock(&state).paused);
        player.toggle();
        assert!(!lock(&state).paused);
    }

    fn playing_station() -> (Player, Arc<Mutex<MockInner>>) {
        let (engine, state) = mock_engine();
        let mut player = Player::new(engine);
        let radio = station("A", "http://a");
        player.play_station(&radio, std::slice::from_ref(&radio));
        (player, state)
    }

    #[test]
    fn verlorene_ausgabe_wird_unbemerkt_neu_aufgebaut() {
        let (mut player, state) = playing_station();
        lock(&state).output_failed = true;

        let snapshot = player.state();

        assert_eq!(lock(&state).rebuilds, 1);
        assert!(snapshot.playing);
        assert_eq!(snapshot.message, None);
    }

    #[test]
    fn gescheiterter_neuaufbau_pausiert_und_resume_versucht_es_erneut() {
        let (mut player, state) = playing_station();
        lock(&state).output_failed = true;
        lock(&state).fail_rebuild = true;

        let snapshot = player.state();
        assert!(snapshot.paused);
        assert!(snapshot.message.is_some());
        player.state();
        assert_eq!(lock(&state).rebuilds, 1, "no retry on every poll");

        player.toggle();
        assert_eq!(lock(&state).rebuilds, 2);
        assert!(lock(&state).paused, "still no device");

        lock(&state).fail_rebuild = false;
        player.resume();
        assert!(!lock(&state).paused);
        assert_eq!(lock(&state).rebuilds, 3);
    }

    #[test]
    fn ausgabe_wird_nur_in_pause_angehalten() {
        let (mut player, state) = playing_station();
        player.suspend_output();
        assert!(!lock(&state).suspended);

        player.pause();
        player.suspend_output();
        assert!(lock(&state).suspended);
    }

    #[test]
    fn zurueckgesetzte_ausgabe_pausiert_und_oeffnet_erst_beim_fortsetzen() {
        let (mut player, state) = playing_station();
        player.reset_output();
        let snapshot = player.state();
        assert!(snapshot.paused);
        assert_eq!(snapshot.message, None);
        assert_eq!(lock(&state).rebuilds, 0);

        player.resume();
        assert_eq!(lock(&state).rebuilds, 1);
        assert!(!player.state().paused);
    }
}
