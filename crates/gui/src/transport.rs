//! Transport controls: the fixed icon row (play/pause, previous/next)
//! and the full-width seek slider in the top panel, plus the vertical
//! main-volume slider and the stacked shuffle/repeat toggles that live
//! in the right panel next to the EQ sliders — all wired to
//! [`core::player::Player`].
//!
//! The seek and volume sliders are plain [`egui::Slider`]s, so clicking
//! and dragging both work. Every control is disabled when there is
//! nothing to control: with no selected playlist tracks and no loaded
//! track, the whole transport is inert (see [`TransportEnabled`]).

use core::player::PlayerState;
use core::queue::Repeat;
use eframe::egui;

use crate::app::App;

/// Which transport controls are usable for the current state.
///
/// `play` starts the selected playlist when no track is loaded yet, so it
/// is enabled whenever either a track is loaded or the selected playlist
/// has tracks. Previous/next and seek need a loaded track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportEnabled {
    pub play_pause: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub volume: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

impl TransportEnabled {
    pub fn for_state(state: &PlayerState, selected_has_tracks: bool, has_duration: bool) -> Self {
        let has_track = state.current_track.is_some();
        let any_target = has_track || selected_has_tracks;
        TransportEnabled {
            play_pause: any_target,
            previous: has_track,
            next: has_track,
            seek: has_track && has_duration,
            volume: any_target,
            shuffle: any_target,
            repeat: any_target,
        }
    }
}

/// Whether the playlist at `selected` exists and contains at least one
/// track.
pub fn selected_has_tracks(playlists: &[core::playlist::Playlist], selected: usize) -> bool {
    playlists
        .get(selected)
        .is_some_and(|playlist| !playlist.tracks.is_empty())
}

/// Formats `secs` as `m:ss` (or `h:mm:ss` at one hour and above).
/// Non-finite or negative values render as `0:00`.
pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.round() as u64;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Cycles the repeat mode: Off -> All -> One -> Off.
pub fn next_repeat(repeat: Repeat) -> Repeat {
    match repeat {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    }
}

fn repeat_label(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => "Repeat: Aus",
        Repeat::All => "Repeat: Alle",
        Repeat::One => "Repeat: Eins",
    }
}

/// Icon for the play/pause button: shows the action the button
/// performs, i.e. the opposite of the current state.
pub fn play_pause_icon(playing: bool) -> &'static str {
    if playing {
        "⏸"
    } else {
        "▶"
    }
}

/// Shuffle icon: a plain text glyph, not a coloured emoji.
pub fn shuffle_icon() -> &'static str {
    "⇄"
}

/// Icon for the repeat button. `Repeat::One` gets a superscript `1`
/// so it is distinguishable from `Repeat::All` by icon alone.
pub fn repeat_icon(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::One => "↻¹",
        Repeat::Off | Repeat::All => "↻",
    }
}

/// Whether the repeat mode is on (anything but `Repeat::Off`).
pub fn repeat_is_active(repeat: Repeat) -> bool {
    !matches!(repeat, Repeat::Off)
}

/// Fixed size of the transport buttons in the icon row below the seek
/// bar: the row is not scaled to the panel width.
const TRANSPORT_BUTTON_SIZE: egui::Vec2 = egui::vec2(72.0, 36.0);

/// Width of the seek slider inside a row of `available_width`, given
/// the *measured* widths of the time labels at both ends and the
/// horizontal item spacing: the slider takes everything in between,
/// so the space left and right of it is exactly symmetric and it
/// spans the full panel width instead of staying at egui's 100 px
/// default.
pub fn seek_slider_width_for(
    available_width: f32,
    left_label_width: f32,
    right_label_width: f32,
    item_spacing: f32,
) -> f32 {
    (available_width - left_label_width - right_label_width - 2.0 * item_spacing).max(50.0)
}

/// Measures the width `text` takes in the body font, so layout
/// reserves exactly as much space for it as it will occupy.
fn measure_text_width(ui: &egui::Ui, text: &str) -> f32 {
    let font_id = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .cloned()
        .unwrap_or_default();
    ui.painter()
        .layout_no_wrap(text.to_owned(), font_id, egui::Color32::WHITE)
        .size()
        .x
}

fn enabled_for(app: &App, state: &PlayerState) -> TransportEnabled {
    TransportEnabled::for_state(
        state,
        selected_has_tracks(&app.playlists, app.selected),
        state.duration_secs.is_some_and(|duration| duration > 0.0),
    )
}

/// Fixed, icon-only transport row (bottom of the top panel):
/// Zurück, Play/Pause, Weiter — centred, fixed button size.
pub fn show_controls(ui: &mut egui::Ui, app: &mut App, state: &PlayerState) {
    let enabled = enabled_for(app, state);
    let has_track = state.current_track.is_some();
    // `horizontal_centered` does not centre here (it anchors at the
    // left edge of the allocate_ui child), so centre the fixed-width
    // group explicitly with a leading space.
    ui.horizontal(|ui| {
        let group_width = 3.0 * TRANSPORT_BUTTON_SIZE.x + 2.0 * ui.spacing().item_spacing.x;
        ui.add_space(((ui.available_width() - group_width) / 2.0).max(0.0));
        if ui
            .add_enabled(
                enabled.previous,
                egui::Button::new("⏮").min_size(TRANSPORT_BUTTON_SIZE),
            )
            .on_hover_text("Zurück")
            .clicked()
        {
            app.player.previous();
        }
        if ui
            .add_enabled(
                enabled.play_pause,
                egui::Button::new(play_pause_icon(state.playing)).min_size(TRANSPORT_BUTTON_SIZE),
            )
            .on_hover_text(if state.playing { "Pause" } else { "Play" })
            .clicked()
        {
            if has_track {
                app.player.toggle();
            } else if let Some(playlist) = app.playlists.get(app.selected).cloned() {
                app.player.play(&playlist);
            }
        }
        if ui
            .add_enabled(
                enabled.next,
                egui::Button::new("⏭").min_size(TRANSPORT_BUTTON_SIZE),
            )
            .on_hover_text("Weiter")
            .clicked()
        {
            app.player.next();
        }
    });
}

/// Seek row directly under the visualizer: time labels at both ends,
/// the slider stretches over the remaining (full) width.
pub fn show_seek(ui: &mut egui::Ui, app: &mut App, state: &PlayerState) {
    let enabled = enabled_for(app, state);
    let duration = state.duration_secs.unwrap_or(0.0);
    // egui sizes a slider at `spacing.slider_width` (100 px default)
    // and does not stretch it in a horizontal layout, so set the
    // width for this row explicitly — from the *measured* label
    // widths, so left and right keep exactly the same space.
    let left_text = format_time(state.position_secs);
    let right_text = format_time(duration);
    let slider_width = seek_slider_width_for(
        ui.available_width(),
        measure_text_width(ui, &left_text),
        measure_text_width(ui, &right_text),
        ui.spacing().item_spacing.x,
    );
    ui.horizontal(|ui| {
        ui.label(left_text);
        ui.spacing_mut().slider_width = slider_width;
        let mut seek = state.position_secs;
        let response = ui.add_enabled(
            enabled.seek,
            egui::Slider::new(&mut seek, 0.0..=duration.max(1.0)).show_value(false),
        );
        // `AudioSource::seek` blocks the UI thread until the decoder
        // thread has applied the seek, so do not seek on every drag
        // frame (on the discard fallback that decodes up to the target
        // per frame). Seek on a plain click and once on release:
        // `drag_stopped()` still updates `seek` from the pointer
        // position in this frame, so it carries the final value.
        if response.drag_stopped() || (response.changed() && !response.dragged()) {
            app.player.seek(seek);
        }
        ui.label(right_text);
    });
}

/// Vertical main-volume column (right panel, next to the EQ sliders),
/// `slider_height` tall. Thicker than the EQ sliders by allocation:
/// the caller gives this column a wider rect than one EQ band.
pub fn show_volume_column(
    ui: &mut egui::Ui,
    app: &mut App,
    state: &PlayerState,
    width: f32,
    slider_height: f32,
) {
    let enabled = enabled_for(app, state);
    // `allocate_ui` inherits the caller's layout (horizontal in the
    // EQ slider row), so force a top-down layout here — otherwise
    // label, slider and % end up side by side.
    ui.allocate_ui_with_layout(
        egui::vec2(width, slider_height + 36.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.label("Vol.");
            ui.allocate_ui_with_layout(
                egui::vec2(width, slider_height),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    let mut volume = state.volume;
                    let response = ui.add_enabled(
                        enabled.volume,
                        egui::Slider::new(&mut volume, 0.0..=1.0)
                            .vertical()
                            .show_value(false),
                    );
                    if response.changed() {
                        app.set_volume(volume);
                        // A plain click jumps the value without dragging:
                        // persist it right away. (During a drag `changed()`
                        // fires on every frame with `dragged()` true, so do
                        // not persist there.)
                        if !response.dragged() && app.remember_volume {
                            app.persist_settings();
                        }
                    }
                    // On the release frame the value is already final, so
                    // `changed()` is false; persist the dragged-to volume
                    // here, once per gesture instead of on every drag frame.
                    if response.drag_stopped() && app.remember_volume {
                        app.persist_settings();
                    }
                    ui.label(format!(
                        "{} %",
                        (volume.clamp(0.0, 1.0) * 100.0).round() as u32
                    ));
                },
            );
        },
    );
}

/// Shuffle and repeat stacked vertically in one column next to the
/// volume slider (right panel). Shuffle is at the top, repeat is
/// aligned with the bottom of the volume slider.
pub fn show_mode_toggles(
    ui: &mut egui::Ui,
    app: &mut App,
    state: &PlayerState,
    width: f32,
    slider_height: f32,
) {
    let enabled = enabled_for(app, state);
    // Force top-down: `allocate_ui` would inherit the caller's
    // horizontal layout and place the buttons side by side.
    // Neutral fills instead of egui's selection colour.
    ui.allocate_ui_with_layout(
        egui::vec2(width, slider_height + 36.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.add_space(16.0);
            let shuffle_resp = ui
                .add_enabled(
                    enabled.shuffle,
                    egui::Button::new(shuffle_icon())
                        .min_size(egui::vec2(width, 36.0))
                        .selected(state.shuffle)
                        .fill(if state.shuffle {
                            egui::Color32::from_rgb(80, 80, 92)
                        } else {
                            egui::Color32::from_rgb(45, 45, 52)
                        }),
                )
                .on_hover_text(if state.shuffle {
                    "Shuffle aus"
                } else {
                    "Shuffle ein"
                });
            ui.add_space((slider_height - 72.0).max(0.0));
            let repeat_resp = ui
                .add_enabled(
                    enabled.repeat,
                    egui::Button::new(repeat_icon(state.repeat))
                        .min_size(egui::vec2(width, 36.0))
                        .selected(repeat_is_active(state.repeat))
                        .fill(if repeat_is_active(state.repeat) {
                            egui::Color32::from_rgb(80, 80, 92)
                        } else {
                            egui::Color32::from_rgb(45, 45, 52)
                        }),
                )
                .on_hover_text(repeat_label(state.repeat));
            if shuffle_resp.clicked() {
                app.player.set_shuffle(!state.shuffle);
            }
            if repeat_resp.clicked() {
                app.player.set_repeat(next_repeat(state.repeat));
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::player::PlayerState;
    use core::playlist::Playlist;

    fn empty_state() -> PlayerState {
        PlayerState {
            current_track: None,
            position_secs: 0.0,
            duration_secs: None,
            playing: false,
            volume: 1.0,
            shuffle: false,
            repeat: Repeat::Off,
            message: None,
        }
    }

    #[test]
    fn format_time_zeigt_minuten_und_sekunden() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(-5.0), "0:00");
        assert_eq!(format_time(f64::NAN), "0:00");
        assert_eq!(format_time(65.4), "1:05");
        assert_eq!(format_time(59.6), "1:00");
        assert_eq!(format_time(3_723.0), "1:02:03");
    }

    #[test]
    fn next_repeat_durchlaeuft_alle_modi() {
        assert_eq!(next_repeat(Repeat::Off), Repeat::All);
        assert_eq!(next_repeat(Repeat::All), Repeat::One);
        assert_eq!(next_repeat(Repeat::One), Repeat::Off);
    }

    #[test]
    fn play_pause_symbol_zeigt_den_gegenteil_des_zustands() {
        assert_eq!(play_pause_icon(false), "▶");
        assert_eq!(play_pause_icon(true), "⏸");
    }

    #[test]
    fn repeat_symbol_unterscheidet_eins_von_alle_und_aus() {
        assert_eq!(shuffle_icon(), "⇄");
        assert_eq!(repeat_icon(Repeat::Off), "↻");
        assert_eq!(repeat_icon(Repeat::All), "↻");
        assert_eq!(repeat_icon(Repeat::One), "↻¹");
        assert!(!repeat_is_active(Repeat::Off));
        assert!(repeat_is_active(Repeat::All));
        assert!(repeat_is_active(Repeat::One));
    }

    #[test]
    fn transport_buttons_sind_um_50_prozent_breiter() {
        assert_eq!(TRANSPORT_BUTTON_SIZE, egui::vec2(72.0, 36.0));
    }

    #[test]
    fn seek_slider_dehnt_sich_symmetrisch_zwischen_den_zeiten() {
        // Gemessene Label-Breiten (25.2 px) plus zwei Abstände (je 6 px):
        // links und rechts bleibt exakt gleich viel Platz.
        assert!((seek_slider_width_for(1134.0, 25.2, 25.2, 6.0) - 1071.6).abs() < 0.01);
        assert_eq!(seek_slider_width_for(60.0, 25.0, 25.0, 6.0), 50.0);
    }

    #[test]
    fn selected_has_tracks_prueft_auswahl_und_inhalt() {
        let playlists = vec![Playlist::new("Leer"), Playlist::new("Leer2")];
        assert!(!selected_has_tracks(&playlists, 0));
        assert!(!selected_has_tracks(&playlists, 99));
        assert!(!selected_has_tracks(&[], 0));
    }

    #[test]
    fn transport_ist_ohne_playlist_und_titel_deaktiviert() {
        let enabled = TransportEnabled::for_state(&empty_state(), false, false);
        assert!(!enabled.play_pause);
        assert!(!enabled.previous);
        assert!(!enabled.next);
        assert!(!enabled.seek);
        assert!(!enabled.volume);
        assert!(!enabled.shuffle);
        assert!(!enabled.repeat);
    }

    #[test]
    fn transport_mit_playlist_startet_aber_navigiert_noch_nicht() {
        let enabled = TransportEnabled::for_state(&empty_state(), true, false);
        assert!(enabled.play_pause);
        assert!(enabled.volume);
        assert!(enabled.shuffle);
        assert!(enabled.repeat);
        assert!(!enabled.previous);
        assert!(!enabled.next);
        assert!(!enabled.seek);
    }

    #[test]
    fn transport_mit_titel_und_dauer_aktiviert_seek() {
        let mut state = empty_state();
        state.current_track = Some(core::track::Track::from_path_fallback(
            std::path::Path::new("/music/Song.mp3"),
        ));
        state.duration_secs = Some(180.0);
        let enabled = TransportEnabled::for_state(&state, false, true);
        assert!(enabled.previous && enabled.next && enabled.seek && enabled.play_pause);
    }
}
