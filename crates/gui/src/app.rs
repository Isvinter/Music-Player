//! Application state and Layout 2.
//!
//! Panels: top = transport + seek + volume (plus the visualizer
//! placeholder, Task 14), right = EQ + settings placeholders (Tasks
//! 13/14), bottom = playlist placeholder (Task 12), central = current
//! track details. All panels are `resizable(true)` with minimum sizes.
//!
//! Playback is driven by `core::player::Player`. When no audio output
//! device is available (e.g. headless), a no-op engine keeps the GUI
//! starting instead of failing; transport controls still update state.

use std::io;
use std::path::Path;
use std::time::Duration;

use core::equalizer::Equalizer;
use core::output::PlayerOutput;
use core::player::{PlaybackEngine, Player, PlayerState};
use core::playlist::Playlist;
use eframe::egui;

use crate::transport;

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

/// Engine used when `PlayerOutput::start` fails (no output device).
/// Accepts every command silently so the UI stays fully interactive.
struct NullEngine;

impl PlaybackEngine for NullEngine {
    fn play(&mut self, _path: &Path) -> io::Result<()> {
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
}

impl App {
    pub fn new() -> Self {
        let (player, has_output_device) = create_player();
        App {
            player,
            playlists: Vec::new(),
            selected: 0,
            eq: Equalizer::default(),
            visualizer_bars: 32,
            visualizer_gradient: false,
            last_message: None,
            has_output_device,
        }
    }

    fn selected_playlist(&self) -> Option<&Playlist> {
        self.playlists.get(self.selected)
    }

    fn show_top_panel(&mut self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::Panel::top("transport")
            .resizable(true)
            .default_size(170.0)
            .min_size(110.0)
            .show(ui, |ui| {
                transport::show(ui, self, state);
                // Visualizer placeholder (Task 14): takes the remaining
                // height so the top panel grows/shrinks with the drag.
                ui.add_space(8.0);
                let available = ui.available_size();
                if available.y > 8.0 {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(22, 22, 26))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(available.x, available.y));
                            ui.label("Visualisierung (Task 14)");
                        });
                }
            });
    }

    fn show_right_panel(&self, ui: &mut egui::Ui) {
        egui::Panel::right("right")
            .resizable(true)
            .default_size(300.0)
            .min_size(200.0)
            .max_size(520.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.heading("Equalizer");
                        ui.label(format!(
                            "10 Bänder, aktuell: {}",
                            self.eq
                                .gains_db
                                .iter()
                                .map(|gain| format!("{gain:+.0} dB"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                        ui.label("EQ-Panel folgt in Task 13.");
                        ui.add_space(12.0);
                        ui.heading("Einstellungen");
                        ui.label(format!(
                            "Visualisierung: {} Balken, {}",
                            self.visualizer_bars,
                            if self.visualizer_gradient {
                                "Verlauf"
                            } else {
                                "flach"
                            }
                        ));
                        ui.label("Einstellungs-Panel folgt in Task 14.");
                        ui.add_space(12.0);
                        ui.label(if self.has_output_device {
                            "Audioausgabe: verfügbar"
                        } else {
                            "Audioausgabe: kein Gerät (Geräte-Engine ersetzt durch Null-Engine)"
                        });
                    });
            });
    }

    fn show_bottom_panel(&self, ui: &mut egui::Ui) {
        egui::Panel::bottom("playlist")
            .resizable(true)
            .default_size(380.0)
            .min_size(140.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.heading("Playlist");
                        match self.selected_playlist() {
                            Some(playlist) => {
                                ui.label(format!(
                                    "{} — {} Titel (Platzhalter bis Task 12)",
                                    playlist.name,
                                    playlist.tracks.len()
                                ));
                            }
                            None => {
                                ui.label("Keine Playlists (Platzhalter bis Task 12).");
                            }
                        }
                        ui.label(format!("{} Playlist(s) geladen.", self.playlists.len()));
                    });
            });
    }

    fn show_central_panel(&self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match &state.current_track {
                    Some(track) => {
                        ui.heading(&track.title);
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
                        ui.heading("MP3 Player");
                        ui.label("Kein Titel läuft. Playlist unten wählen und Play drücken.");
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
        // Poll once per frame: state() lazily advances to the next track
        // when the current one has finished.
        let state = self.player.state();
        if let Some(ref message) = state.message {
            self.last_message = Some(message.clone());
        }
        // Repaint only while playing so the seek bar and auto-advance
        // keep moving; idle frames are not redrawn.
        if state.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        self.show_top_panel(ui, &state);
        self.show_right_panel(ui);
        self.show_bottom_panel(ui);
        self.show_central_panel(ui, &state);
    }
}
