//! Plain data handed to Swift, converted from the core's types.

use std::fmt;

use player_core::player::{PlayerMessage, PlayerState};
use player_core::presets::PresetError;
use player_core::queue::Repeat;
use player_core::radio::{RadioStation, RadioValidationError};
use player_core::track::Track;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlaylistInfo {
    pub id: String,
    pub name: String,
    pub track_count: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TrackInfo {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u64>,
    /// The file no longer exists.
    pub missing: bool,
}

impl TrackInfo {
    /// Checks the disk for the file.
    pub(crate) fn probe(track: &Track) -> TrackInfo {
        TrackInfo {
            missing: !track.path.exists(),
            ..TrackInfo::playable(track)
        }
    }

    pub(crate) fn playable(track: &Track) -> TrackInfo {
        TrackInfo {
            id: track.id.to_string(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_secs: track.duration_secs,
            missing: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StationInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub genre: Option<String>,
}

impl From<&RadioStation> for StationInfo {
    fn from(station: &RadioStation) -> StationInfo {
        StationInfo {
            id: station.id.to_string(),
            name: station.name.clone(),
            url: station.url.clone(),
            genre: station.genre.clone(),
        }
    }
}

/// Outcome of an import.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AddResult {
    pub added: u32,
    /// Paths that are not playable MP3 files, as they were passed in.
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PresetInfo {
    pub name: String,
    /// Ten gains in dB, one per band.
    pub gains: Vec<f32>,
    pub builtin: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VisualizerSettings {
    /// 16, 32 or 64.
    pub bars: u32,
    pub gradient: bool,
}

/// The files a [`crate::Library`] keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StoreKind {
    Playlists,
    Stations,
    Settings,
}

/// Why a change to the library was refused; nothing was changed then.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum AppError {
    NotFound,
    EmptyName,
    /// Another preset already has this name.
    DuplicateName,
    /// Built-in presets cannot be replaced.
    BuiltinName,
    EmptyUrl,
    /// Not an `http://` or `https://` URL.
    InvalidUrl,
    DuplicateUrl,
    InvalidValue,
    /// Reading or writing failed, e.g. because the storage is full.
    Storage {
        reason: String,
    },
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> AppError {
        AppError::Storage {
            reason: error.to_string(),
        }
    }
}

impl From<RadioValidationError> for AppError {
    fn from(error: RadioValidationError) -> AppError {
        match error {
            RadioValidationError::EmptyName => AppError::EmptyName,
            RadioValidationError::EmptyUrl => AppError::EmptyUrl,
            RadioValidationError::InvalidScheme => AppError::InvalidUrl,
            RadioValidationError::DuplicateUrl => AppError::DuplicateUrl,
        }
    }
}

impl From<PresetError> for AppError {
    fn from(error: PresetError) -> AppError {
        match error {
            PresetError::EmptyName => AppError::EmptyName,
            PresetError::BuiltinName => AppError::BuiltinName,
            PresetError::DuplicateName => AppError::DuplicateName,
            PresetError::NotFound => AppError::NotFound,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl From<RepeatMode> for Repeat {
    fn from(mode: RepeatMode) -> Repeat {
        match mode {
            RepeatMode::Off => Repeat::Off,
            RepeatMode::All => Repeat::All,
            RepeatMode::One => Repeat::One,
        }
    }
}

impl From<Repeat> for RepeatMode {
    fn from(repeat: Repeat) -> RepeatMode {
        match repeat {
            Repeat::Off => RepeatMode::Off,
            Repeat::All => RepeatMode::All,
            Repeat::One => RepeatMode::One,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PlaybackItem {
    Track { track: TrackInfo },
    Station { station: StationInfo },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlaybackStatus {
    /// Nothing is loaded.
    Stopped,
    Playing,
    Paused,
    /// A station is being contacted for the first time.
    Connecting,
    /// A station dropped and is being contacted again.
    Reconnecting,
}

/// What is being played right now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlaybackState {
    pub item: Option<PlaybackItem>,
    pub status: PlaybackStatus,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    /// Takes effect when a playlist is started.
    pub shuffle: bool,
    pub repeat: RepeatMode,
}

impl From<&PlayerState> for PlaybackState {
    fn from(state: &PlayerState) -> PlaybackState {
        let item = match (&state.current_track, &state.current_station) {
            (Some(track), _) => Some(PlaybackItem::Track {
                track: TrackInfo::playable(track),
            }),
            (None, Some(station)) => Some(PlaybackItem::Station {
                station: station.into(),
            }),
            (None, None) => None,
        };
        // Everything else counts as playing, also the moments in which the
        // decoder starts or the end of a track is still audible.
        let status = if item.is_none() {
            PlaybackStatus::Stopped
        } else if state.paused {
            PlaybackStatus::Paused
        } else if state.reconnecting {
            PlaybackStatus::Reconnecting
        } else if state.connecting {
            PlaybackStatus::Connecting
        } else {
            PlaybackStatus::Playing
        };
        PlaybackState {
            item,
            status,
            position_secs: state.position_secs,
            duration_secs: state.duration_secs,
            shuffle: state.shuffle,
            repeat: state.repeat.into(),
        }
    }
}

/// A problem during playback, to be worded by the app.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PlayerNotice {
    /// The playlist or station to play no longer exists.
    NotFound,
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
    /// All attempts to reach a station failed.
    StationUnreachable {
        name: String,
    },
    OutputLost {
        reason: String,
    },
}

impl From<PlayerMessage> for PlayerNotice {
    fn from(message: PlayerMessage) -> PlayerNotice {
        match message {
            PlayerMessage::PlaylistEmpty => PlayerNotice::PlaylistEmpty,
            PlayerMessage::Skipped { titles } => PlayerNotice::Skipped { titles },
            PlayerMessage::TrackFailed { title, reason } => {
                PlayerNotice::TrackFailed { title, reason }
            }
            PlayerMessage::SeekFailed { reason } => PlayerNotice::SeekFailed { reason },
            PlayerMessage::StationFailed { name, reason } => {
                PlayerNotice::StationFailed { name, reason }
            }
            PlayerMessage::StationUnreachable { name } => PlayerNotice::StationUnreachable { name },
            PlayerMessage::OutputLost { reason } => PlayerNotice::OutputLost { reason },
        }
    }
}
