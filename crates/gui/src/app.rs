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
use core::radio::{RadioStation, RadioStore};
use core::settings::{Settings, SettingsStore};
use eframe::egui;

use crate::equalizer_panel;
use crate::heading;
use crate::playlist_panel;
use crate::radio_panel;
use crate::settings_panel;
use crate::theme;
use crate::transport;
use crate::visualizer;

/// Applies the amber theme from [`crate::theme`]. Call once from the
/// eframe creation callback, before the first frame.
pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = theme::BG_PANEL;
    visuals.window_fill = theme::BG_WINDOW;
    visuals.extreme_bg_color = theme::BG_EXTREME;
    visuals.text_edit_bg_color = Some(theme::FIELD);
    visuals.faint_bg_color = theme::BG_EXTREME;
    visuals.window_stroke = egui::Stroke::new(1.0, theme::BORDER);
    visuals.window_corner_radius = theme::RADIUS_LG.into();
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.hyperlink_color = theme::ACCENT;
    visuals.warn_fg_color = theme::ACCENT;
    visuals.error_fg_color = theme::DANGER;
    visuals.disabled_alpha = 0.45;
    visuals.weak_text_color = Some(theme::TEXT_SECONDARY);
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    visuals.widgets.noninteractive.bg_fill = theme::BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = theme::BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, theme::BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, theme::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = theme::RADIUS_MD.into();

    visuals.widgets.inactive.bg_fill = theme::SURFACE;
    visuals.widgets.inactive.weak_bg_fill = theme::SURFACE;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, theme::BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, theme::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = theme::RADIUS_MD.into();

    visuals.widgets.hovered.bg_fill = theme::SURFACE_RAISED;
    visuals.widgets.hovered.weak_bg_fill = theme::SURFACE_RAISED;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, theme::BORDER_STRONG);
    // Brighter amber foreground on hover so hovered slider handles
    // and button text stand out against the raised surface.
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, theme::ACCENT_HOVER);
    visuals.widgets.hovered.corner_radius = theme::RADIUS_MD.into();

    visuals.widgets.active.bg_fill = theme::ACCENT_ACTIVE;
    visuals.widgets.active.weak_bg_fill = theme::ACCENT_ACTIVE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, theme::ACCENT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, theme::ACCENT_TEXT);
    visuals.widgets.active.corner_radius = theme::RADIUS_MD.into();

    visuals.widgets.open.bg_fill = theme::FIELD;
    visuals.widgets.open.weak_bg_fill = theme::SURFACE;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, theme::BORDER);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, theme::TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = theme::RADIUS_MD.into();

    visuals.selection.bg_fill = theme::ACCENT;
    visuals.selection.stroke = egui::Stroke::new(1.0, theme::ACCENT_TEXT);

    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = theme::SPACING_ITEM;
        style.spacing.window_margin = theme::SPACING_WINDOW_MARGIN;
        style.spacing.slider_rail_height = 6.0;
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(theme::FONT_BODY),
        );
    });
}

/// Reserved heights of the fixed rows under the visualizer in the
/// top panel. The visualizer gets whatever height remains, so the
/// panel content always fills the panel exactly (see the panel-size
/// drift pitfall in `docs/improvements-next-session.md`).
const TOP_VISUALIZER_GAP: f32 = 8.0;
const TOP_MESSAGE_HEIGHT: f32 = 18.0;
const TOP_GAP: f32 = 4.0;
const TOP_SEEK_HEIGHT: f32 = 28.0;
const TOP_CONTROLS_HEIGHT: f32 = 36.0;

/// What a Space press should do, depending on text-input focus and
/// whether a track or station is currently loaded.
#[derive(Debug, PartialEq, Eq)]
enum SpaceAction {
    Ignore,
    Toggle,
    StartSelected,
}

fn space_action(text_edit_focused: bool, loaded: bool) -> SpaceAction {
    if text_edit_focused {
        SpaceAction::Ignore
    } else if loaded {
        SpaceAction::Toggle
    } else {
        SpaceAction::StartSelected
    }
}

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

    fn is_paused(&self) -> bool {
        true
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

/// Which list the bottom panel shows: playlists or radio stations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomView {
    Playlists,
    Radios,
}

pub struct App {
    pub player: Player,
    pub playlists: Vec<Playlist>,
    pub selected: usize,
    /// Which view the bottom panel shows.
    pub bottom_view: BottomView,
    /// Radio stations (persisted via [`RadioStore`]).
    pub radios: Vec<RadioStation>,
    /// Radio persistence (JSON in the app data directory).
    pub radio_store: RadioStore,
    /// Index of the selected radio station in `radios`.
    pub selected_radio: usize,
    /// Last radio-panel status (added/removed/saved, load errors).
    pub radio_status: Option<String>,
    /// Whether the "add radio station" dialog is open.
    pub show_add_radio: bool,
    /// Whether the "edit radio station" dialog is open.
    pub show_edit_radio: bool,
    /// Index of the station being edited, when `show_edit_radio`.
    pub edit_radio_index: Option<usize>,
    /// Buffers for the add/edit radio dialogs.
    pub radio_name: String,
    pub radio_url: String,
    pub radio_genre: String,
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
    /// Column widths of the playlist (artist, album, duration) and the
    /// radio list (genre, URL); persisted in the settings.
    pub playlist_columns: [f32; 3],
    pub radio_columns: [f32; 2],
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
                Some("Playlist-Datei ist beschädigt – Playlists wurden nicht geladen, Sicherung liegt als playlists.json.corrupt vor.".to_owned()),
            ),
            Err(core::playlist::StoreError::Io(error)) => (
                Vec::new(),
                Some(format!("Playlists konnten nicht geladen werden: {error}")),
            ),
        };
        // Load persisted radio stations like the playlists: a missing
        // file yields an empty list, a corrupt or unreadable one starts
        // empty with a message instead of crashing.
        let radio_store = RadioStore::default();
        let (radios, radio_status) = match radio_store.load() {
            Ok(radios) => (radios, None),
            Err(core::radio::StoreError::Corrupt) => (
                Vec::new(),
                Some(
                    "Radiosender-Datei ist beschädigt – Radiosender wurden nicht geladen, Sicherung liegt als radios.json.corrupt vor."
                        .to_owned(),
                ),
            ),
            Err(core::radio::StoreError::Io(error)) => (
                Vec::new(),
                Some(format!("Radiosender konnten nicht geladen werden: {error}")),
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
            Err(core::settings::StoreError::Corrupt) => {
                settings_status =
                    Some("Einstellungs-Datei ist beschädigt – Standardwerte geladen, Sicherung liegt als settings.json.corrupt vor.".to_owned());
                Settings::default()
            }
            Err(core::settings::StoreError::Io(error)) => {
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
            bottom_view: BottomView::Playlists,
            radios,
            radio_store,
            selected_radio: 0,
            radio_status,
            show_add_radio: false,
            show_edit_radio: false,
            edit_radio_index: None,
            radio_name: String::new(),
            radio_url: String::new(),
            radio_genre: String::new(),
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
            playlist_columns: settings.playlist_columns,
            radio_columns: settings.radio_columns,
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

    /// Saves `radios` atomically via [`RadioStore::save`]. On failure
    /// the error is stored in `radio_status` and `false` is returned,
    /// so callers only report success when this is true.
    pub fn persist_radios(&mut self) -> bool {
        match self.radio_store.save(&self.radios) {
            Ok(()) => true,
            Err(error) => {
                self.radio_status = Some(format!(
                    "Radiosender konnten nicht gespeichert werden: {error}"
                ));
                false
            }
        }
    }

    /// Starts playback of the station at `index` and selects it. An
    /// out-of-range index does nothing.
    pub fn play_station_at(&mut self, index: usize) {
        let Some(station) = self.radios.get(index).cloned() else {
            return;
        };
        self.selected_radio = index;
        let radios = self.radios.clone();
        self.player.play_station(&station, &radios);
    }

    /// Toggles playback when a track or station is loaded; otherwise
    /// starts the currently selected source: the selected station in
    /// the radio view, or the selected playlist in the playlist view.
    pub fn play_selected_source(&mut self) {
        let state = self.player.state();
        if state.current_track.is_some() || state.current_station.is_some() {
            self.player.toggle();
            return;
        }
        match self.bottom_view {
            BottomView::Radios => {
                if self.selected_radio < self.radios.len() {
                    self.play_station_at(self.selected_radio);
                }
            }
            BottomView::Playlists => {
                if let Some(playlist) = self.playlists.get(self.selected).cloned() {
                    self.player.play(&playlist);
                }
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
            eq_gains: None,
            playlist_columns: self.playlist_columns,
            radio_columns: self.radio_columns,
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
                        .fill(theme::BG_EXTREME)
                        .stroke(egui::Stroke::new(1.0, theme::BORDER))
                        .corner_radius(theme::RADIUS_LG)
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
                        ui.colored_label(theme::STATUS, message.as_str());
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

    fn show_right_panel(
        &mut self,
        ui: &mut egui::Ui,
        state: &PlayerState,
    ) -> egui::InnerResponse<egui::scroll_area::ScrollAreaOutput<()>> {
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
                    })
            })
    }

    fn show_bottom_panel(&mut self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::Panel::bottom("playlist")
            .resizable(true)
            .default_size(380.0)
            .min_size(140.0)
            .show(ui, |ui| {
                // Segmented tabs: selected = amber fill with dark text,
                // unselected = raised outline with muted text, so the
                // two tabs read as one control, not two free buttons.
                let tab_width = ui.available_width();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let playlists_selected = self.bottom_view == BottomView::Playlists;
                    if ui
                        .add(
                            egui::Button::selectable(
                                playlists_selected,
                                egui::RichText::new("Playlists")
                                    .size(theme::FONT_HEADING)
                                    .color(if playlists_selected {
                                        theme::ACCENT_TEXT
                                    } else {
                                        theme::TEXT_PRIMARY
                                    }),
                            )
                            .min_size(egui::vec2(130.0, 40.0))
                            .corner_radius(theme::RADIUS_MD)
                            .fill(if playlists_selected {
                                theme::ACCENT
                            } else {
                                theme::SURFACE
                            })
                            .stroke(egui::Stroke::new(
                                1.0,
                                if playlists_selected {
                                    theme::ACCENT
                                } else {
                                    theme::BORDER_STRONG
                                },
                            )),
                        )
                        .clicked()
                    {
                        self.bottom_view = BottomView::Playlists;
                    }
                    let radios_selected = self.bottom_view == BottomView::Radios;
                    if ui
                        .add(
                            egui::Button::selectable(
                                radios_selected,
                                egui::RichText::new("Radiosender")
                                    .size(theme::FONT_HEADING)
                                    .color(if radios_selected {
                                        theme::ACCENT_TEXT
                                    } else {
                                        theme::TEXT_PRIMARY
                                    }),
                            )
                            .min_size(egui::vec2(130.0, 40.0))
                            .corner_radius(theme::RADIUS_MD)
                            .fill(if radios_selected {
                                theme::ACCENT
                            } else {
                                theme::SURFACE
                            })
                            .stroke(egui::Stroke::new(
                                1.0,
                                if radios_selected {
                                    theme::ACCENT
                                } else {
                                    theme::BORDER_STRONG
                                },
                            )),
                        )
                        .clicked()
                    {
                        self.bottom_view = BottomView::Radios;
                    }
                });
                // Common amber line under both tabs (as in the mockup),
                // spanning the full panel width.
                let (line_rect, _) =
                    ui.allocate_exact_size(egui::vec2(tab_width, 2.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    line_rect,
                    egui::CornerRadius::same(theme::RADIUS_SM as u8),
                    theme::ACCENT,
                );
                ui.add_space(4.0);
                match self.bottom_view {
                    BottomView::Playlists => playlist_panel::show(ui, self, state),
                    BottomView::Radios => radio_panel::show(ui, self, state),
                }
            });
    }

    fn show_central_panel(&self, ui: &mut egui::Ui, state: &PlayerState) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if let Some(station) = &state.current_station {
                        heading::show(ui, "Aktueller Sender");
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&station.name)
                                    .strong()
                                    .size(theme::FONT_TITLE)
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .wrap(),
                        );
                        if let Some(genre) = &station.genre {
                            ui.label(
                                egui::RichText::new(format!("Genre: {genre}"))
                                    .size(theme::FONT_SUBTITLE)
                                    .color(theme::TEXT_SECONDARY),
                            );
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "Position: {} / --:--",
                                transport::format_time(state.position_secs)
                            ))
                            .size(theme::FONT_SUBTITLE)
                            .color(theme::TEXT_SECONDARY),
                        );
                        if state.connecting {
                            ui.colored_label(theme::ACCENT, "Verbinde …");
                        } else if state.reconnecting {
                            ui.colored_label(
                                theme::TEXT_SECONDARY,
                                "Verbindung wird wiederhergestellt …",
                            );
                        } else if transport::offers_pause(state) {
                            ui.colored_label(theme::ACCENT, "Läuft");
                        } else {
                            ui.colored_label(theme::TEXT_SECONDARY, "Pausiert");
                        }
                    } else {
                        heading::show(ui, "Aktueller Track");
                        match &state.current_track {
                            Some(track) => {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&track.title)
                                            .strong()
                                            .size(theme::FONT_TITLE)
                                            .color(theme::TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                                if let Some(artist) = &track.artist {
                                    ui.label(
                                        egui::RichText::new(format!("Künstler: {artist}"))
                                            .size(theme::FONT_SUBTITLE)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                }
                                if let Some(album) = &track.album {
                                    ui.label(
                                        egui::RichText::new(format!("Album: {album}"))
                                            .size(theme::FONT_SUBTITLE)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Position: {} / {}",
                                        transport::format_time(state.position_secs),
                                        state.duration_secs.map_or_else(
                                            || "--:--".to_string(),
                                            transport::format_time
                                        )
                                    ))
                                    .size(theme::FONT_SUBTITLE)
                                    .color(theme::TEXT_SECONDARY),
                                );
                                if transport::offers_pause(state) {
                                    ui.colored_label(theme::ACCENT, "Läuft");
                                } else {
                                    ui.colored_label(theme::TEXT_SECONDARY, "Pausiert");
                                }
                            }
                            None => {
                                ui.colored_label(
                                    theme::TEXT_MUTED,
                                    "Kein Titel läuft. Playlist unten wählen und Play drücken.",
                                );
                            }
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
        // Space toggles playback, like most players. When a text field
        // is focused, the space belongs to the field: `consume_key`
        // does not check focus (and `TextEdit` reads events via the
        // non-mutating `filtered_events`), so only consume the key and
        // act when no text field is focused. When nothing is loaded
        // yet, Space starts the selected source of the visible bottom
        // view, mirroring the Play button.
        let text_edit_focused = ui.ctx().text_edit_focused();
        if !text_edit_focused
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Space))
        {
            let loaded = {
                let state = self.player.state();
                state.current_track.is_some() || state.current_station.is_some()
            };
            match space_action(text_edit_focused, loaded) {
                // Unreachable: guarded by `!text_edit_focused` above.
                SpaceAction::Ignore => {}
                SpaceAction::Toggle => self.player.toggle(),
                SpaceAction::StartSelected => self.play_selected_source(),
            }
        }
        // Poll once per frame: state() lazily advances to the next track
        // when the current one has finished.
        let state = self.player.state();
        if let Some(ref message) = state.message {
            self.last_message = Some(message.to_string());
        }
        // Repaint while playing, at about 30 fps, so the seek bar and
        // the visualizer keep moving — and while `draining`: the
        // decoder is finished but the buffered tail is still playing
        // out, so `playing` is already false while the next track
        // still has to be started by the `state()` poll above.
        // Gating on `playing` alone froze playback at every track
        // change until the next mouse/keyboard input. `connecting` and
        // `reconnecting` keep radio status updates flowing while the
        // stream is not playing yet. Paused and idle frames are not
        // redrawn, so paused bars freeze and idle CPU stays near zero.
        if state.playing || state.draining || state.connecting || state.reconnecting {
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
    fn apply_theme_pins_body_text_to_font_body() {
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).text_styles[&egui::TextStyle::Body].size,
            theme::FONT_BODY
        );
    }

    #[test]
    fn visualizer_hoehe_reserviert_seek_steuerung_und_meldung() {
        // 170 px Panel: 8 (Abstand) + 18 (Meldung) + 4 + 28 (Seek)
        // + 4 + 36 (Steuerung) = 98 px Reserve, Rest für Visualisierung.
        assert_eq!(visualizer_height_for(170.0), 72.0);
    }

    #[test]
    fn visualizer_hoehe_wird_bei_zu_kleinem_panel_auf_null_geklemmt() {
        assert_eq!(visualizer_height_for(98.0), 0.0);
        assert_eq!(visualizer_height_for(40.0), 0.0);
    }

    #[test]
    fn space_action_ignoriert_bei_aktivem_textfeld() {
        assert_eq!(space_action(true, true), SpaceAction::Ignore);
        assert_eq!(space_action(true, false), SpaceAction::Ignore);
    }

    #[test]
    fn space_action_ohne_textfeld_wechselt_oder_startet() {
        assert_eq!(space_action(false, true), SpaceAction::Toggle);
        assert_eq!(space_action(false, false), SpaceAction::StartSelected);
    }

    #[test]
    fn play_selected_source_spielt_ausgewaehlten_sender_in_radio_ansicht() {
        let mut app = App::new();
        app.player = Player::new(NullEngine);
        app.radios = vec![
            core::radio::RadioStation::new("Erster".to_owned(), "http://x/1.mp3".to_owned(), None),
            core::radio::RadioStation::new(
                "Zweiter".to_owned(),
                "http://x/2.mp3".to_owned(),
                Some("Pop".to_owned()),
            ),
        ];
        app.bottom_view = BottomView::Radios;
        app.selected_radio = 1;

        app.play_selected_source();

        assert_eq!(
            app.player
                .state()
                .current_station
                .as_ref()
                .map(|station| station.name.as_str()),
            Some("Zweiter")
        );
        assert_eq!(app.selected_radio, 1);
    }

    #[test]
    fn play_selected_source_in_playlist_ansicht_mit_leerer_playlist_startet_keinen_sender() {
        let mut app = App::new();
        app.player = Player::new(NullEngine);
        app.playlists = vec![Playlist::new("Leer")];
        app.selected = 0;
        app.radios = vec![core::radio::RadioStation::new(
            "Sender".to_owned(),
            "http://x/s.mp3".to_owned(),
            None,
        )];
        app.bottom_view = BottomView::Playlists;
        app.selected_radio = 0;

        app.play_selected_source();

        let state = app.player.state();
        assert!(state.current_station.is_none());
        assert!(state.current_track.is_none());
    }

    #[test]
    fn rechtes_panel_waechst_nicht_pro_frame() {
        let ctx = egui::Context::default();
        super::apply_theme(&ctx);
        let mut app = App::new();
        app.player = Player::new(NullEngine);
        let mut widths = Vec::new();
        for _ in 0..5 {
            let state = app.player.state();
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_max(
                        egui::pos2(0.0, 0.0),
                        egui::pos2(1150.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let response = app.show_right_panel(ui, &state);
                    widths.push(response.response.rect.width());
                },
            );
            output.drop_without_applying_deltas();
        }
        assert!(
            widths
                .windows(2)
                .all(|pair| (pair[1] - pair[0]).abs() < 0.5),
            "right panel must not drift: {widths:?}"
        );
    }

    #[test]
    fn play_station_at_mit_ungueltigem_index_startet_nichts() {
        let mut app = App::new();
        app.player = Player::new(NullEngine);
        app.radios = vec![core::radio::RadioStation::new(
            "Sender".to_owned(),
            "http://x/s.mp3".to_owned(),
            None,
        )];

        app.play_station_at(99);

        assert!(app.player.state().current_station.is_none());
    }
}
