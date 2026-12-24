//! The player thread and the handle Swift uses to drive it.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use player_core::equalizer::Equalizer;
use player_core::output::SpectrumHandle;
use player_core::player::Player;

use crate::library::Library;
use crate::types::*;

/// How often the player is polled while something plays. Automatic track
/// changes happen in [`Player::state`], so this must go on while the
/// screen is locked.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// How long playback has to rest before the audio stream is stopped.
#[cfg(not(test))]
const SUSPEND_AFTER: Duration = Duration::from_secs(10);
#[cfg(test)]
const SUSPEND_AFTER: Duration = Duration::from_millis(300);

/// Fixed output level of −3 dB. The app has no volume slider, and this
/// headroom keeps the limiter from working all the time with a raised EQ.
const OUTPUT_LEVEL: f32 = 0.708;

const SAMPLE_RATE: u32 = 44_100;
const CHANNELS: u16 = 2;

/// Receives news from the player thread. Implementations must return
/// quickly, i.e. pass the value on to the main thread.
#[uniffi::export(with_foreign)]
pub trait PlayerListener: Send + Sync {
    /// Called once at start and after every change, during playback about
    /// five times a second because of the position.
    fn on_state(&self, state: PlaybackState);
    fn on_notice(&self, notice: PlayerNotice);
}

enum Command {
    PlayPlaylist {
        playlist_id: String,
        track_id: Option<String>,
    },
    PlayStation(String),
    Pause,
    Resume,
    Toggle,
    Next,
    Previous,
    Seek(f64),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    SetEq(Vec<f32>),
    SetVisualizerActive(bool),
    ResetOutput,
}

/// Drives the playback. All methods return immediately; the results
/// arrive at the [`PlayerListener`]. Playback ends when this is released.
#[derive(uniffi::Object)]
pub struct PlayerController {
    commands: Sender<Command>,
    spectrum: Arc<OnceLock<SpectrumHandle>>,
}

#[uniffi::export]
impl PlayerController {
    /// Starts the player thread with the saved equalizer curve. The audio
    /// output is only opened when something is played.
    #[uniffi::constructor]
    pub fn new(
        library: Arc<Library>,
        listener: Arc<dyn PlayerListener>,
    ) -> Result<PlayerController, AppError> {
        PlayerController::start(library, listener, || {
            Player::with_deferred_output(SAMPLE_RATE, CHANNELS)
        })
    }

    /// Plays a playlist, starting with `track_id` if given.
    pub fn play_playlist(&self, playlist_id: String, track_id: Option<String>) {
        self.send(Command::PlayPlaylist {
            playlist_id,
            track_id,
        });
    }

    /// Plays a station; next and previous move through all stations.
    pub fn play_station(&self, station_id: String) {
        self.send(Command::PlayStation(station_id));
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn resume(&self) {
        self.send(Command::Resume);
    }

    pub fn toggle(&self) {
        self.send(Command::Toggle);
    }

    pub fn next(&self) {
        self.send(Command::Next);
    }

    /// Restarts the track, or goes back within its first three seconds.
    pub fn previous(&self) {
        self.send(Command::Previous);
    }

    /// Only for tracks; stations ignore it.
    pub fn seek(&self, position_secs: f64) {
        self.send(Command::Seek(position_secs));
    }

    pub fn set_shuffle(&self, shuffle: bool) {
        self.send(Command::SetShuffle(shuffle));
    }

    pub fn set_repeat(&self, repeat: RepeatMode) {
        self.send(Command::SetRepeat(repeat));
    }

    /// Makes an equalizer curve audible, see [`Library::save_eq_gains`]
    /// for keeping it.
    pub fn set_eq(&self, gains: Vec<f32>) {
        self.send(Command::SetEq(gains));
    }

    /// Off at start. Switch it on only while the visualizer is visible.
    pub fn set_visualizer_active(&self, active: bool) {
        self.send(Command::SetVisualizerActive(active));
    }

    /// The current spectrum as `bars` values from 0 to 1. Cheap enough to
    /// be called for every frame.
    pub fn spectrum(&self, bars: u32) -> Vec<f32> {
        self.spectrum
            .get()
            .map_or_else(Vec::new, |spectrum| spectrum.bars(bars as usize))
    }

    /// To be called when iOS restarted its media services: pauses, and the
    /// next play or resume opens the output again.
    pub fn reset_output(&self) {
        self.send(Command::ResetOutput);
    }
}

impl PlayerController {
    /// `create_player` runs on the player thread, because an audio stream
    /// may not be moved between threads on every platform.
    fn start(
        library: Arc<Library>,
        listener: Arc<dyn PlayerListener>,
        create_player: impl FnOnce() -> Player + Send + 'static,
    ) -> Result<PlayerController, AppError> {
        let (commands, receiver) = mpsc::channel();
        let spectrum = Arc::new(OnceLock::new());
        let thread_spectrum = Arc::clone(&spectrum);
        std::thread::Builder::new()
            .name("player".to_owned())
            .spawn(move || {
                let mut player = create_player();
                player.set_volume(OUTPUT_LEVEL);
                player.set_spectrum_enabled(false);
                player.set_eq(&equalizer(&library.eq_gains()));
                let _ = thread_spectrum.set(player.spectrum_handle());
                run(player, &library, &receiver, listener.as_ref());
            })?;
        Ok(PlayerController { commands, spectrum })
    }

    fn send(&self, command: Command) {
        // Fails only if the thread is gone, and then nobody can react.
        let _ = self.commands.send(command);
    }
}

/// What the thread does while no command arrives.
enum Idle {
    /// Something plays: poll it.
    Poll,
    /// Playback rests: stop the output at this time.
    SuspendAt(Instant),
    /// The output is stopped: nothing to do.
    Sleep,
}

/// Runs until the [`PlayerController`] is dropped.
fn run(
    mut player: Player,
    library: &Library,
    commands: &Receiver<Command>,
    listener: &dyn PlayerListener,
) {
    let mut reported = None;
    let mut idle = Idle::Poll;
    loop {
        let mut state = player.state();
        if let Some(message) = state.message.take() {
            listener.on_notice(message.into());
        }
        let state = PlaybackState::from(&state);
        let resting = matches!(
            state.status,
            PlaybackStatus::Stopped | PlaybackStatus::Paused
        );
        if reported.as_ref() != Some(&state) {
            listener.on_state(state.clone());
            reported = Some(state);
        }

        idle = match idle {
            _ if !resting => Idle::Poll,
            Idle::Poll => Idle::SuspendAt(Instant::now() + SUSPEND_AFTER),
            idle => idle,
        };
        let received = match idle {
            Idle::Poll => commands.recv_timeout(POLL_INTERVAL),
            Idle::SuspendAt(at) => {
                commands.recv_timeout(at.saturating_duration_since(Instant::now()))
            }
            Idle::Sleep => commands.recv().map_err(RecvTimeoutError::from),
        };
        match received {
            Ok(command) => apply(command, &mut player, library, listener),
            Err(RecvTimeoutError::Timeout) => {
                if resting {
                    player.suspend_output();
                    idle = Idle::Sleep;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn apply(command: Command, player: &mut Player, library: &Library, listener: &dyn PlayerListener) {
    match command {
        Command::PlayPlaylist {
            playlist_id,
            track_id,
        } => {
            let Some(playlist) = library.playlist(&playlist_id) else {
                listener.on_notice(PlayerNotice::NotFound);
                return;
            };
            let Some(track_id) = track_id else {
                player.play(&playlist);
                return;
            };
            match playlist
                .tracks
                .iter()
                .position(|track| track.id.to_string() == track_id)
            {
                Some(index) => player.play_from(&playlist, index),
                None => listener.on_notice(PlayerNotice::NotFound),
            }
        }
        Command::PlayStation(id) => match library.station_with_list(&id) {
            Some((index, stations)) => player.play_station(&stations[index], &stations),
            None => listener.on_notice(PlayerNotice::NotFound),
        },
        Command::Pause => player.pause(),
        Command::Resume => player.resume(),
        Command::Toggle => player.toggle(),
        Command::Next => player.next(),
        Command::Previous => player.previous(),
        Command::Seek(seconds) => player.seek(seconds),
        Command::SetShuffle(shuffle) => player.set_shuffle(shuffle),
        Command::SetRepeat(repeat) => player.set_repeat(repeat.into()),
        Command::SetEq(gains) => player.set_eq(&equalizer(&gains)),
        Command::SetVisualizerActive(active) => player.set_spectrum_enabled(active),
        Command::ResetOutput => player.reset_output(),
    }
}

/// Missing or invalid bands stay flat, surplus ones are ignored.
fn equalizer(gains: &[f32]) -> Equalizer {
    let mut eq = Equalizer::new(SAMPLE_RATE);
    for (band, gain) in gains
        .iter()
        .enumerate()
        .filter(|(_, gain)| gain.is_finite())
    {
        eq.set_gain(band, *gain);
    }
    eq
}

#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
