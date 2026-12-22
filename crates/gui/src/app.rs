//! Application state and Layout 2.
//!
//! Panels: top = visualizer, full-width seek and the fixed icon
//! transport row (including shuffle/repeat), right = EQ + vertical
//! main volume + settings, bottom = playlist panel, central =
//! current track details. All panels are `resizable(true)` with
//! minimum sizes.
//!
//! Playback is driven by `core::player::Player`. When no audio output
//! device is available (e.g. headless), a no-op engine keeps the GUI
//! starting instead of failing; transport controls still update state.

use std::io;
use std::time::Duration;

use core::audio::PlaySource;
use core::equalizer::Equalizer;
use core::output::PlayerOutput;
use core::player::{PlaybackEngine, Player, PlayerState};
use core::playlist::{Playlist, PlaylistStore};
use core::presets::PresetStore;
use eframe::egui;

use crate::equalizer_panel;
use crate::heading;
use crate::playlist_panel;
use crate::settings_panel::{self, Settings, SettingsStore};
use crate::transport;
use crate::visualizer;

/// Applies the dark, compact theme: dark visuals with tighter item
/// spacing and window margins. Call once from the eframe creation
/// callback, before the first frame.
pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(30, 30, 34);
    visuals.window_fill = egui::Color32::from_rgb(36, 36, 42);
    visuals.extreme_bg_color = egui::Color32::from_rgb(22, 22, 26);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.window_margin = egui::Margin::symmetric(8, 6);
        style.spacing.slider_rail_height = 4.0;
    });
}

/// Neutral grey for status and message lines — no accent colour, so
/// they fit the dark UI.
pub const STATUS_COLOR: egui::Color32 = egui::Color32::from_rgb(175, 175, 185);

/// Reserved heights of the fixed rows under the visualizer in the
/// top panel. The visualizer gets whatever height remains, so the
/// panel content always fills the panel exactly (see the panel-size
/// drift pitfall in `docs/improvements-next-session.md`).
const TOP_VISUALIZER_GAP: f32 = 8.0;
const TOP_MESSAGE_HEIGHT: f32 = 18.0;
const TOP_GAP: f32 = 4.0;
const TOP_SEEK_HEIGHT: f32 = 28.0;
const TOP_CONTROLS_HEIGHT: f32 = 36.0;

/// Height left for the visualizer in a top panel of `available_height`,
/// after reserving the message, seek and transport rows. Clamped at
/// zero for panels too small to show any bars.
fn visualizer_height_for(available_height: f32) -> f32 {
    let reserve = TOP_VISUALIZER_GAP
        + TOP_MESSAGE_HEIGHT
        + TOP_GAP
        + TOP_SEEK_HEIGHT
        + TOP_GAP
        + TOP_CONTROLS_HEIGHT;
    (available_height - reserve).max(0.0)
}

/// Engine used when `PlayerOutput::start` fails (no output device).
/// Accepts every command silently so the UI stays fully interactive.
struct NullEngine;

impl PlaybackEngine for NullEngine {
    fn play(&mut self, _source: &PlaySource) -> io::Result<()> {
        Ok(())
    }

    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn stop(&mut self) {}

    fn seek(&mut self, _seconds: f64) -> io::Result<()> {
        Ok(())
    }

    fn position(&self) -> f64 {
        0.0
    }

    fn duration_secs(&self) -> Option<f64> {
        None
    }

    fn is_playing(&self) -> bool {
        false
    }

    fn is_finished(&self) -> bool {
        false
    }

    fn is_decoder_finished(&self) -> bool {
        false
    }

    fn set_volume(&mut self, _volume: f32) {}
    fn set_eq(&mut self, _eq: &Equalizer) {}
}

fn create_player() -> (Player, bool) {
    match PlayerOutput::start(44_100, 2) {
        Ok(output) => (Player::with_output(output), true),
        Err(_) => (Player::new(NullEngine), false),
    }
}

pub struct App {
    pub player: Player,
    pub playlists: Vec<Playlist>,
    pub selected: usize,
    pub eq: Equalizer,
    pub visualizer_bars: usize,
    pub visualizer_gradient: bool,
    /// Last non-`None` `PlayerState::message`; `state()` consumes the
    /// message, so the GUI keeps the latest one for display.
    pub last_message: Option<String>,
    /// Whether a real audio output device was available at startup.
    pub has_output_device: bool,
    /// Playlist persistence (JSON in the app data directory).
    pub store: PlaylistStore,
    /// Last playlist-panel status (added/removed/saved, load errors);
    /// shown in the bottom panel until the next status replaces it.
    pub playlist_status: Option<String>,
    /// Rows selected in the selected playlist (runtime only).
    pub selection: crate::playlist_panel::RowSelection,
    /// Whether the "new playlist" dialog is open, and its name buffer.
    pub show_new_playlist: bool,
    pub new_playlist_name: String,
    /// Whether the "rename playlist" dialog is open, and its buffer.
    pub show_rename_playlist: bool,
    pub rename_playlist_name: String,
    /// Whether the "delete playlist" confirmation dialog is open.
    pub show_delete_playlist: bool,
    /// User EQ presets plus the default preset name (persisted inside
    /// the settings file).
    pub preset_store: PresetStore,
    /// Settings persistence (JSON in the app data directory).
    pub settings_store: SettingsStore,
    /// Whether the last volume should be restored at startup.
    pub remember_volume: bool,
    /// Last volume forwarded via [`App::set_volume`]; persisted when
    /// `remember_volume` is on.
    pub last_volume: f32,
    /// Last settings-save outcome, shown in the settings panel.
    pub settings_status: Option<String>,
    /// Last EQ preset operation outcome, shown in the EQ panel.
    pub eq_status: Option<String>,
    /// Name of the preset currently applied, or `None` when the gains
    /// were adjusted manually.
    pub selected_preset: Option<String>,
    /// Buffer for the "save user preset" name field.
    pub new_preset_name: String,
    /// Buffer for the "rename user preset" name field.
    pub rename_preset_name: String,
    /// Whether the EQ panel shows the delete confirmation for the
    /// selected user preset.
    pub confirm_delete_preset: bool,
}

impl App {
    pub fn new() -> Self {
        let (player, has_output_device) = create_player();
        // Load persisted playlists; a missing file yields an empty
        // list, a corrupt or unreadable one starts empty with a
        // message instead of crashing (see Task 4 / review focus).
        let store = PlaylistStore::default();
        let (playlists, playlist_status) = match store.load() {
            Ok(playlists) => (playlists, None),
            Err(core::playlist::StoreError::Corrupt) => (
                Vec::new(),
                Some("Playlist-Datei ist beschädigt – Playlists wurden nicht geladen.".to_owned()),
            ),
            Err(core::playlist::StoreError::Io(error)) => (
                Vec::new(),
                Some(format!("Playlists konnten nicht geladen werden: {error}")),
            ),
        };
        // Load persisted settings; a missing file yields the defaults,
        // a corrupt or unreadable one starts with defaults and a status
        // message instead of crashing (mirrors the playlist load above).
        let mut settings_status: Option<String> = None;
        let mut selected_preset: Option<String> = None;
        let settings_store = SettingsStore::default();
        let settings = match settings_store.load() {
            Ok(settings) => settings,
            Err(crate::settings_panel::StoreError::Corrupt) => {
                settings_status =
                    Some("Einstellungs-Datei ist beschädigt – Standardwerte geladen.".to_owned());
                Settings::default()
            }
            Err(crate::settings_panel::StoreError::Io(error)) => {
                settings_status = Some(format!(
                    "Einstellungen konnten nicht geladen werden: {error}"
                ));
                Settings::default()
            }
        };
        let mut eq = Equalizer::default();
        let mut player = player;
        if settings.preset_store.apply_default(&mut eq) {
            // A default preset exists; keep it selected in the EQ panel.
            selected_preset = settings.preset_store.default_name.clone();
        }
        player.set_eq(&eq);
        let mut last_volume = 1.0;
        if settings.remember_volume {
            player.set_volume(settings.volume);
            last_volume = settings.volume;
        }
        App {
            player,
            playlists,
            selected: 0,
            eq,
            visualizer_bars: settings.visualizer_bars,
            visualizer_gradient: settings.visualizer_gradient,
            last_message: None,
            has_output_device,
            store,
            playlist_status,
            selection: crate::playlist_panel::RowSelection::new(),
            show_new_playlist: false,
            new_playlist_name: String::new(),
            show_rename_playlist: false,
            rename_playlist_name: String::new(),
            show_delete_playlist: false,
            preset_store: settings.preset_store,
            settings_store,
            remember_volume: settings.remember_volume,
            last_volume,
            settings_status,
            eq_status: None,
            selected_preset,
            new_preset_name: String::new(),
            rename_preset_name: String::new(),
            confirm_delete_preset: false,
        }
    }

    /// Saves `playlists` atomically via [`PlaylistStore::save`]. On
    /// failure the error is stored in `playlist_status` and `false`
    /// is returned, so callers only report success when this is true.
    pub fn persist_playlists(&mut self) -> bool {
        match self.store.save(&self.playlists) {
            Ok(()) => true,
            Err(error) => {
                self.playlist_status = Some(format!(
                    "Playlists konnten nicht gespeichert werden: {error}"
                ));
                false
            }
        }
    }

    /// Persists the current settings snapshot (visualizer options,
    /// volume memory, preset store) atomically via
    /// [`SettingsStore::save`]. On failure the error is stored in
    /// `settings_status` and `false` is returned.
    pub fn persist_settings(&mut self) -> bool {
        let settings = Settings {
            visualizer_bars: self.visualizer_bars,
            visualizer_gradient: self.visualizer_gradient,
            remember_volume: self.remember_volume,
            volume: self.last_volume,
            preset_store: self.preset_store.clone(),
        };
        match self.settings_store.save(&settings) {
            Ok(()) => true,
            Err(error) => {
                self.settings_status = Some(format!(
                    "Einstellungen konnten nicht gespeichert werden: {error}"
                ));
                false
            }
        }
    }

    /// Forwards the current EQ to the engine's DSP chain.
    pub fn set_eq(&mut self) {
        self.player.set_eq(&self.eq);
    }

    /// Forwards `volume` to the player and remembers it for the
    /// "Lautstärke merken" setting. Persistence happens on the
    /// transport slider's release, not on every drag frame.
    pub fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume);
        self.last_volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    fn show_top_panel(&mut self, ui: &mut egui::Ui, state: &PlayerState) {
        // Panel id `transport-v2`: the previous id's persisted size
        // drifted to the full window height while `Layout::bottom_up`
        // anchored at the panel's infinite cursor (see
        // `visualizer_height_for`); a fresh id discards that state
        // and falls back to `default_size`.
        egui::Panel::top("transport-v2")
            .resizable(true)
            .default_size(170.0)
            .min_size(130.0)
            .show(ui, |ui| {
                // Top-down, one `allocate_ui` section per row, each
                // forced to its reserved height with `set_min_height`
                // (otherwise `allocate_ui` advances only by the inner
                // content's height). The visualizer section gets the
                // remaining height, so the content fills the panel
                // exactly and egui persists the correct size.
                // Zero vertical item spacing: the gaps between sections
                // are the explicit `add_space` calls below. The implicit
                // spacing between `allocate_ui` sections would add a
                // constant overflow, which then compounds frame by
                // frame because the visualizer section grows with the
                // (growing) available height.
                ui.spacing_mut().item_spacing.y = 0.0;
                let available = ui.available_size();
                let visualizer_height = visualizer_height_for(available.y);
                ui.allocate_ui(egui::vec2(available.x, visualizer_height), |ui| {
                    ui.set_min_height(visualizer_height);
                    // Do NOT call `set_min_size(available)` inside the
                    // Frame: the Frame already subtracts its margins
                    // from `available`, so forcing the content to the
                    // full `available` made the Frame's outer rect grow
                    // by the margin (16 px) every frame, and egui stored
                    // that grown size as the panel's persisted state.
                    // The visualizer allocates the (already
                    // margin-subtracted) available size itself.
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(22, 22, 26))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            visualizer::show(ui, self);
                        });
                });
                ui.add_space(TOP_VISUALIZER_GAP);
                // Fixed-height message row, reserved even when empty,
                // so the rows below do not jump when a message appears.
                ui.allocate_ui(egui::vec2(available.x, TOP_MESSAGE_HEIGHT), |ui| {
                    ui.set_min_height(TOP_MESSAGE_HEIGHT);
                    if let Some(message) = &self.last_message {
                        ui.colored_label(STATUS_COLOR, message.as_str());
                    }
                });
                ui.add_space(TOP_GAP);
                ui.allocate_ui(egui::vec2(available.x, TOP_SEEK_HEIGHT), |ui| {
                    ui.set_min_height(TOP_SEEK_HEIGHT);
                    transport::show_seek(ui, self, state);
                });
                ui.add_space(TOP_GAP);
                ui.allocate_ui(egui::vec2(available.x, TOP_CONTROLS_HEIGHT), |ui| {
                    ui.set_min_height(TOP_CONTROLS_HEIGHT);
                    transport::show_controls(ui, self, state);
                });
            });
    }

    fn show_right_panel(&mut self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::Panel::right("right")
            .resizable(true)
            // The slider row distributes its width over the ten EQ
            // bands plus the fixed volume column; 400 px keeps every
            // EQ band usable at the minimum.
            .default_size(460.0)
            .min_size(400.0)
            .max_size(560.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        equalizer_panel::show(ui, self, state);
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);
                        settings_panel::show(ui, self, state);
                    });
            });
    }

    fn show_bottom_panel(&mut self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::Panel::bottom("playlist")
            .resizable(true)
            .default_size(380.0)
            .min_size(140.0)
            .show(ui, |ui| {
                playlist_panel::show(ui, self, state);
            });
    }

    fn show_central_panel(&self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    heading::show(ui, "Aktueller Track");
                    match &state.current_track {
                        Some(track) => {
                            ui.label(egui::RichText::new(&track.title).strong().size(16.0));
                            if let Some(artist) = &track.artist {
                                ui.label(format!("Künstler: {artist}"));
                            }
                            if let Some(album) = &track.album {
                                ui.label(format!("Album: {album}"));
                            }
                            ui.label(format!(
                                "Position: {} / {}",
                                transport::format_time(state.position_secs),
                                state
                                    .duration_secs
                                    .map_or_else(|| "--:--".to_string(), transport::format_time)
                            ));
                            ui.label(if state.playing { "Läuft" } else { "Pausiert" });
                        }
                        None => {
                            ui.label("Kein Titel läuft. Playlist unten wählen und Play drücken.");
                        }
                    }
                });
        });
    }
}

impl Default for App {
    fn default() -> Self {
        App::new()
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Space toggles playback, like most players. `consume_key`
        // returns false when a text field already consumed the keystroke
        // for editing, so typing a space in a name field does nothing.
        // When no track is loaded yet, Space starts the selected
        // playlist, mirroring the Play button.
        if ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Space))
        {
            if self.player.state().current_track.is_some() {
                self.player.toggle();
            } else if let Some(playlist) = self.playlists.get(self.selected).cloned() {
                self.player.play(&playlist);
            }
        }
        // Poll once per frame: state() lazily advances to the next track
        // when the current one has finished.
        let state = self.player.state();
        if let Some(ref message) = state.message {
            self.last_message = Some(message.clone());
        }
        // Repaint while playing, at about 30 fps, so the seek bar and
        // the visualizer keep moving — and while `draining`: the
        // decoder is finished but the buffered tail is still playing
        // out, so `playing` is already false while the next track
        // still has to be started by the `state()` poll above.
        // Gating on `playing` alone froze playback at every track
        // change until the next mouse/keyboard input. Paused and idle
        // frames are not redrawn, so paused bars freeze and idle CPU
        // stays near zero.
        if state.playing || state.draining {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }

        self.show_top_panel(ui, &state);
        self.show_right_panel(ui, &state);
        self.show_bottom_panel(ui, &state);
        self.show_central_panel(ui, &state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visualizer_hoehe_reserviert_seek_steuerung_und_meldung() {
        // 170 px Panel: 8 (Abstand) + 18 (Meldung) + 4 + 28 (Seek)
        // + 4 + 36 (Steuerung) = 98 px Reserve, Rest für Visualisierung.
        assert_eq!(visualizer_height_for(170.0), 72.0);
    }

    #[test]
    fn status_farbe_ist_neutral_grau_ohne_orange() {
        assert_eq!(STATUS_COLOR, egui::Color32::from_rgb(175, 175, 185));
        assert_ne!(STATUS_COLOR, egui::Color32::from_rgb(255, 180, 120));
    }

    #[test]
    fn visualizer_hoehe_wird_bei_zu_kleinem_panel_auf_null_geklemmt() {
        assert_eq!(visualizer_height_for(98.0), 0.0);
        assert_eq!(visualizer_height_for(40.0), 0.0);
    }
}
