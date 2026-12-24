//! The only interface between the Rust core and the iOS app; UniFFI
//! generates the Swift side from it.
//!
//! [`Library`] owns playlists, stations and settings together with their
//! files. [`PlayerController`] owns the playback: it only queues commands
//! for its own thread, so no call from the UI ever waits for audio or
//! network.

mod controller;
mod library;
mod types;

#[cfg(test)]
mod test_support;

pub use controller::{PlayerController, PlayerListener};
pub use library::Library;
pub use types::*;

uniffi::setup_scaffolding!();
