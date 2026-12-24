//! Transport controls: the fixed icon row (previous, play/pause, next,
//! shuffle, repeat) and the full-width seek slider in the top panel,
//! plus the vertical main-volume slider in the right panel next to
//! the EQ sliders — all wired to [`core::player::Player`].
//!
//! The seek and volume sliders are plain [`egui::Slider`]s, so clicking
//! and dragging both work. Every control is disabled when there is
//! nothing to control: with no selected playlist tracks and no loaded
//! track, the whole transport is inert (see [`TransportEnabled`]).

use core::player::PlayerState;
use core::queue::Repeat;
use eframe::egui;
use eframe::egui::NumExt;

use crate::app::{App, BottomView};
use crate::theme;

/// Which transport controls are usable for the current state.
///
/// `play` starts the selected playlist (or, in the radio view, the
/// selected station) when nothing is loaded yet, so it is enabled
/// whenever a track or station is loaded or the visible view has a
/// target: the selected playlist in the Playlists view, a valid
/// selected station in the Radios view. A non-empty playlist must not
/// enable the transport in the Radios view, where starting would
/// silently do nothing. Previous/next need a loaded track or station;
/// seek needs a track with a duration. In radio mode shuffle and
/// repeat are off.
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
    pub fn for_state(
        state: &PlayerState,
        selected_has_tracks: bool,
        selected_has_radio: bool,
        has_duration: bool,
        is_radio: bool,
        bottom_view: BottomView,
    ) -> Self {
        let has_track = state.current_track.is_some();
        let view_target = match bottom_view {
            BottomView::Playlists => selected_has_tracks,
            BottomView::Radios => selected_has_radio,
        };
        let any_target = has_track || is_radio || view_target;
        TransportEnabled {
            play_pause: any_target,
            previous: has_track || is_radio,
            next: has_track || is_radio,
            seek: has_track && has_duration && !is_radio,
            volume: any_target,
            shuffle: any_target && !is_radio,
            repeat: any_target && !is_radio,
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

/// Whether a radio station exists at `selected`.
pub fn selected_has_radio(radios: &[core::radio::RadioStation], selected: usize) -> bool {
    radios.get(selected).is_some()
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

/// Whether the play/pause button offers "pause": something is loaded and
/// not paused, including while connecting and in the last seconds of a
/// track, where `state.playing` is already `false`.
pub fn offers_pause(state: &PlayerState) -> bool {
    (state.current_track.is_some() || state.current_station.is_some()) && !state.paused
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
/// Number of buttons in the icon row: Zurück, Play/Pause, Weiter,
/// Shuffle, Repeat.
const TRANSPORT_BUTTON_COUNT: usize = 5;

/// Width of the whole fixed-size icon row at `item_spacing`, used to
/// centre the group in the top panel.
fn transport_group_width(item_spacing: f32) -> f32 {
    TRANSPORT_BUTTON_COUNT as f32 * TRANSPORT_BUTTON_SIZE.x
        + (TRANSPORT_BUTTON_COUNT as f32 - 1.0) * item_spacing
}

/// Label above the main-volume slider, spelled out so the slider is
/// recognisable as the master volume at a glance.
pub const VOLUME_LABEL: &str = "Lautstärke";
/// Font size of [`VOLUME_LABEL`]: the same 16 px as the playing
/// track's title in the central panel.
pub const VOLUME_LABEL_FONT_SIZE: f32 = 16.0;
/// Primary-text colour of [`VOLUME_LABEL`], like the track title
/// stands out from the body text around it.
pub const VOLUME_LABEL_COLOR: egui::Color32 = theme::TEXT_PRIMARY;
/// Height of the header row above the sliders. The volume column
/// puts its label in a row of this height; the EQ bands reserve an
/// empty row of the same height, so every slider starts at the same
/// top. Tall enough for the 16 px label with slack.
pub const VOLUME_HEADER_HEIGHT: f32 = 24.0;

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
        selected_has_radio(&app.radios, app.selected_radio),
        state.duration_secs.is_some_and(|duration| duration > 0.0),
        state.is_radio,
        app.bottom_view,
    )
}

/// Fixed, icon-only transport row (bottom of the top panel):
/// Zurück, Play/Pause, Weiter, Shuffle, Repeat — centred, fixed
/// button size. Shuffle and repeat belong here with the other
/// playback controls; their active state is shown by an amber fill.
pub fn show_controls(ui: &mut egui::Ui, app: &mut App, state: &PlayerState) {
    let enabled = enabled_for(app, state);
    let has_loaded = state.current_track.is_some() || state.current_station.is_some();
    // `horizontal_centered` does not centre here (it anchors at the
    // left edge of the allocate_ui child), so centre the fixed-width
    // group explicitly with a leading space.
    ui.horizontal(|ui| {
        let group_width = transport_group_width(ui.spacing().item_spacing.x);
        ui.add_space(((ui.available_width() - group_width) / 2.0).max(0.0));
        if ui
            .add_enabled(
                enabled.previous,
                egui::Button::new(egui::RichText::new("⏮").color(theme::TEXT_PRIMARY))
                    .min_size(TRANSPORT_BUTTON_SIZE)
                    .corner_radius(theme::RADIUS_MD)
                    .fill(theme::SURFACE)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .on_hover_text("Zurück")
            .clicked()
        {
            app.player.previous();
        }
        if ui
            .add_enabled(
                enabled.play_pause,
                egui::Button::new(
                    egui::RichText::new(play_pause_icon(offers_pause(state)))
                        .color(theme::ACCENT_TEXT),
                )
                .min_size(TRANSPORT_BUTTON_SIZE)
                .corner_radius(theme::RADIUS_MD)
                .fill(theme::ACCENT)
                .stroke(egui::Stroke::new(1.0, theme::ACCENT)),
            )
            .on_hover_text(if offers_pause(state) { "Pause" } else { "Play" })
            .clicked()
        {
            if has_loaded {
                app.player.toggle();
            } else {
                app.play_selected_source();
            }
        }
        if ui
            .add_enabled(
                enabled.next,
                egui::Button::new(egui::RichText::new("⏭").color(theme::TEXT_PRIMARY))
                    .min_size(TRANSPORT_BUTTON_SIZE)
                    .corner_radius(theme::RADIUS_MD)
                    .fill(theme::SURFACE)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .on_hover_text("Weiter")
            .clicked()
        {
            app.player.next();
        }
        if ui
            .add_enabled(
                enabled.shuffle,
                egui::Button::new(egui::RichText::new(shuffle_icon()).color(if state.shuffle {
                    theme::ACCENT
                } else {
                    theme::TEXT_PRIMARY
                }))
                .min_size(TRANSPORT_BUTTON_SIZE)
                .corner_radius(theme::RADIUS_MD)
                .selected(state.shuffle)
                .fill(if state.shuffle {
                    theme::ROW_CURRENT
                } else {
                    theme::SURFACE
                })
                .stroke(egui::Stroke::new(
                    1.0,
                    if state.shuffle {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    },
                )),
            )
            .on_hover_text(if state.shuffle {
                "Shuffle aus"
            } else {
                "Shuffle ein"
            })
            .clicked()
        {
            app.player.set_shuffle(!state.shuffle);
        }
        if ui
            .add_enabled(
                enabled.repeat,
                egui::Button::new(egui::RichText::new(repeat_icon(state.repeat)).color(
                    if repeat_is_active(state.repeat) {
                        theme::ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    },
                ))
                .min_size(TRANSPORT_BUTTON_SIZE)
                .corner_radius(theme::RADIUS_MD)
                .selected(repeat_is_active(state.repeat))
                .fill(if repeat_is_active(state.repeat) {
                    theme::ROW_CURRENT
                } else {
                    theme::SURFACE
                })
                .stroke(egui::Stroke::new(
                    1.0,
                    if repeat_is_active(state.repeat) {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    },
                )),
            )
            .on_hover_text(repeat_label(state.repeat))
            .clicked()
        {
            app.player.set_repeat(next_repeat(state.repeat));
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
        ui.label(
            egui::RichText::new(&left_text)
                .size(theme::FONT_SUBTITLE)
                .color(theme::TEXT_SECONDARY),
        );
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
        ui.label(
            egui::RichText::new(&right_text)
                .size(theme::FONT_SUBTITLE)
                .color(theme::TEXT_SECONDARY),
        );
    });
}

/// Vertical main-volume column (right panel, next to the EQ sliders),
/// `slider_height` tall. Thicker than the EQ sliders by allocation:
/// the caller gives this column a wider rect than one EQ band.
/// Returns the slider's and the percentage label's responses.
pub fn show_volume_column(
    ui: &mut egui::Ui,
    app: &mut App,
    state: &PlayerState,
    width: f32,
    slider_height: f32,
) -> (egui::Response, egui::Response) {
    let enabled = enabled_for(app, state);
    // Built exactly like an EQ band (`ui.vertical` + `allocate_ui`
    // rows): `allocate_ui_with_layout` with a tall desired height
    // centres its frame in the horizontal row's initial height and
    // shifts the whole column down by one row, while a `vertical`
    // scope always starts at the row's top.
    ui.vertical(|ui| {
        // Header row of fixed height (the EQ bands reserve the same
        // height, empty), so the slider starts at the same top as
        // every EQ slider. The label is centred in it with
        // `Label::halign(Align::Center)` and styled like the playing
        // track's title, so it reads as the master volume, not as one
        // more EQ band. Reserve the row with `allocate_space` and
        // paint the label into it only after the slider below:
        // "Lautstärke" at 16 px is a few px wider than the column, so
        // a wrapping label would take two lines and a non-wrapping
        // one would widen the column's used rect and shift the
        // slider — either way the tops/centre would drift from the
        // EQ bands. `put` into the reserved rect keeps the full label
        // without touching the layout; `Label::extend` only keeps it
        // on a single line, it does not centre it.
        let header_rect =
            egui::Rect::from_min_size(ui.cursor().min, egui::vec2(width, VOLUME_HEADER_HEIGHT));
        ui.allocate_space(egui::vec2(width, VOLUME_HEADER_HEIGHT));
        let slider_and_volume = ui
            .allocate_ui(egui::vec2(width, slider_height), |ui| {
                // Reserve the column width: `allocate_ui` only reserves
                // the space actually used, and a vertical slider is only
                // as wide as its handle, so without this the column
                // shrinks and the row bunches up on the left.
                ui.set_min_width(width);
                // Reserve the slider height too, so the column cursor
                // moves below the slider (the centred child Ui does not
                // advance the parent cursor) and the percentage label
                // below does not overlap the slider.
                ui.set_min_height(slider_height);
                // A vertical slider takes its length from
                // `spacing.slider_width` (100 px by default), so set it
                // to the slider height or the slider stays shorter than
                // its allocated row.
                ui.spacing_mut().slider_width = slider_height;
                // A vertical slider is always placed left-aligned in its
                // parent, so give it a child Ui whose rect is centred in
                // the column (offset by half the remaining width). The
                // thickness is the same value the slider uses for its
                // desired size.
                let thickness = ui
                    .text_style_height(&egui::TextStyle::Body)
                    .at_least(ui.spacing().interact_size.y);
                let origin = ui.cursor().min;
                let slider_rect = egui::Rect::from_min_max(
                    egui::pos2(origin.x + ((width - thickness) / 2.0).max(0.0), origin.y),
                    egui::pos2(
                        origin.x + ((width + thickness) / 2.0),
                        origin.y + slider_height,
                    ),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(slider_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let mut volume = state.volume;
                let response = child.add_enabled(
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
                (response, volume)
            })
            .inner;
        let (slider_response, volume) = slider_and_volume;
        // Percentage below the slider, in the full column width (not
        // in the slider's narrow child Ui, where "100 %" would wrap
        // onto several lines), centred like the label above.
        let label_response = ui
            .with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} %",
                        (volume.clamp(0.0, 1.0) * 100.0).round() as u32
                    ))
                    .color(theme::TEXT_SECONDARY),
                )
            })
            .inner;
        // Paint the header label directly instead of `ui.put` with a
        // Label widget: "Lautstärke" at 16 px is wider than the 72 px
        // column, so a Label would grow this column's `min_rect` past
        // the reserved width, and the right Panel would store the
        // grown Frame rect and widen by that overflow every frame.
        // Painter text does not affect the layout. (`.strong()` is
        // colour-only in egui 0.38, already covered by the explicit
        // `VOLUME_LABEL_COLOR`.)
        ui.painter().text(
            header_rect.center(),
            egui::Align2::CENTER_CENTER,
            VOLUME_LABEL,
            egui::FontId::proportional(VOLUME_LABEL_FONT_SIZE),
            VOLUME_LABEL_COLOR,
        );
        (slider_response, label_response)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::player::PlayerState;
    use core::playlist::Playlist;

    fn empty_state() -> PlayerState {
        PlayerState {
            current_track: None,
            current_station: None,
            is_radio: false,
            connecting: false,
            reconnecting: false,
            position_secs: 0.0,
            duration_secs: None,
            playing: false,
            paused: false,
            draining: false,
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
    fn volume_label_ist_ausgeschrieben_hell_und_16_px_wie_der_titel() {
        assert_eq!(VOLUME_LABEL, "Lautstärke");
        assert_eq!(VOLUME_LABEL_FONT_SIZE, 16.0);
        assert_eq!(VOLUME_LABEL_COLOR, theme::TEXT_PRIMARY);
    }

    #[test]
    fn play_button_akzent_unterscheidet_sich_von_unausgewählten_button() {
        assert_ne!(theme::ACCENT, theme::SURFACE);
    }

    #[test]
    fn volume_kopfzeile_passt_zum_label_und_richtet_die_slider_aus() {
        // The header row must hold the 16 px label with slack, and
        // EQ bands reserve the same header height so every slider
        // starts at the same top.
        assert_eq!(VOLUME_HEADER_HEIGHT, 24.0);
    }

    #[test]
    fn controls_gruppe_enthaelt_auch_shuffle_und_repeat() {
        // Zurück, Play/Pause, Weiter, Shuffle, Repeat — eine mittig
        // zentrierte Gruppe gleich großer Buttons.
        assert_eq!(TRANSPORT_BUTTON_COUNT, 5);
        assert_eq!(transport_group_width(6.0), 5.0 * 72.0 + 4.0 * 6.0);
        assert_eq!(transport_group_width(0.0), 360.0);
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
        let enabled = TransportEnabled::for_state(
            &empty_state(),
            false,
            false,
            false,
            false,
            BottomView::Playlists,
        );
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
        let enabled = TransportEnabled::for_state(
            &empty_state(),
            true,
            false,
            false,
            false,
            BottomView::Playlists,
        );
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
        let enabled =
            TransportEnabled::for_state(&state, false, false, true, false, BottomView::Playlists);
        assert!(enabled.previous && enabled.next && enabled.seek && enabled.play_pause);
    }

    #[test]
    fn transport_in_radio_ansicht_ohne_gueltigen_sender_ignoriert_playlist() {
        // A non-empty selected playlist must not enable the transport in
        // the Radios view when no valid station is selected:
        // `play_selected_source` would take the Radios branch and do
        // nothing.
        let enabled = TransportEnabled::for_state(
            &empty_state(),
            true,
            false,
            false,
            false,
            BottomView::Radios,
        );
        assert!(!enabled.play_pause);
        assert!(!enabled.previous);
        assert!(!enabled.next);
        assert!(!enabled.seek);
        assert!(!enabled.volume);
        assert!(!enabled.shuffle);
        assert!(!enabled.repeat);
    }

    #[test]
    fn transport_in_radio_ansicht_mit_gueltigem_sender_aktiviert_play_ohne_playlist() {
        let enabled = TransportEnabled::for_state(
            &empty_state(),
            false,
            true,
            false,
            false,
            BottomView::Radios,
        );
        assert!(enabled.play_pause);
        assert!(enabled.volume);
        assert!(!enabled.previous);
        assert!(!enabled.next);
        assert!(!enabled.seek);
    }

    #[test]
    fn selected_has_radio_prueft_auswahl() {
        let radios = vec![core::radio::RadioStation::new(
            "Sender".to_owned(),
            "http://x/s.mp3".to_owned(),
            None,
        )];
        assert!(selected_has_radio(&radios, 0));
        assert!(!selected_has_radio(&radios, 99));
        assert!(!selected_has_radio(&[], 0));
    }

    #[test]
    fn transport_im_radio_modus_deaktiviert_shuffle_repeat_und_seek() {
        let mut state = empty_state();
        state.current_station = Some(core::radio::RadioStation::new(
            "S".to_owned(),
            "http://x/s.mp3".to_owned(),
            None,
        ));
        state.is_radio = true;
        let enabled =
            TransportEnabled::for_state(&state, false, false, false, true, BottomView::Radios);
        assert!(enabled.previous && enabled.next && enabled.play_pause);
        assert!(!enabled.shuffle && !enabled.repeat && !enabled.seek);
    }

    #[test]
    fn pause_wird_auch_im_titelende_angeboten() {
        let mut state = empty_state();
        assert!(!offers_pause(&state));

        // Decoder finished, tail still audible: `playing` is false.
        state.current_track = Some(core::track::Track::from_path_fallback(
            std::path::Path::new("/music/A.mp3"),
        ));
        state.draining = true;
        assert!(offers_pause(&state));

        state.paused = true;
        assert!(!offers_pause(&state));
    }
}
