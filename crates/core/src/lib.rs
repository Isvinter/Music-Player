//! Core library for the MP3 player.
//!
//! GUI-independent functionality: track metadata, playlists and
//! persistence, equalizer, playback queue semantics, and the audio
//! pipeline (decoding, DSP, output).

pub mod audio;
pub mod equalizer;
pub mod metadata;
pub mod output;
pub mod player;
pub mod playlist;
pub mod presets;
pub mod queue;
pub mod radio;
pub mod settings;
pub mod spectrum;
pub mod storage;
pub mod track;
