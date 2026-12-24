//! Visualizer (top panel): FFT bars from the latest spectrum snapshot.
//!
//! The snapshot from [`core::player::Player::spectrum_snapshot`] (1024
//! normalized values, bin 0 = DC) is aggregated into the configured
//! number of bars — 16, 32 or 64, see
//! [`core::settings::VISUALIZER_BAR_CHOICES`] — with a
//! logarithmic frequency distribution: each bar covers the maximum of
//! the FFT bins assigned to it, so low frequencies get narrow bin
//! ranges and high frequencies wide ones. Bars are drawn flat
//! ([`bar_color`] with `gradient == false`) or with a height-based
//! gradient when [`App::visualizer_gradient`] is set.
//!
//! Repainting is driven by [`crate::app::App::ui`], which requests a
//! repaint while playing or while the buffered tail of a finished
//! track is still draining (about 30 fps); when paused no repaint is
//! requested, so the last drawn bars freeze and an idle app draws
//! nothing.

use eframe::egui;

use core::spectrum::{aggregate_bars, sanitize};

use crate::app::App;

/// Single colour used for every bar when the visualizer is flat.
pub const FLAT_COLOR: egui::Color32 = crate::theme::ACCENT;

/// Gradient stops (value, RGB), interpolated linearly in value between
/// stops: blue at silence, through teal and yellow, to red at full
/// scale.
const GRADIENT_STOPS: [(f32, (u8, u8, u8)); 4] = [
    (0.0, (40, 90, 180)),
    (0.5, (40, 200, 160)),
    (0.8, (240, 200, 60)),
    (1.0, (230, 70, 50)),
];

/// Colour for a bar of normalized `value`: the single [`FLAT_COLOR`]
/// when `gradient` is false, otherwise a blue-to-red gradient by
/// height.
pub fn bar_color(value: f32, gradient: bool) -> egui::Color32 {
    if !gradient {
        return FLAT_COLOR;
    }
    gradient_color(sanitize(value))
}

fn gradient_color(value: f32) -> egui::Color32 {
    for window in GRADIENT_STOPS.windows(2) {
        let (low_value, low_rgb) = window[0];
        let (high_value, high_rgb) = window[1];
        if value <= high_value {
            let fraction = ((value - low_value) / (high_value - low_value)).clamp(0.0, 1.0);
            return egui::Color32::from_rgb(
                lerp_channel(low_rgb.0, high_rgb.0, fraction),
                lerp_channel(low_rgb.1, high_rgb.1, fraction),
                lerp_channel(low_rgb.2, high_rgb.2, fraction),
            );
        }
    }
    let (_, rgb) = GRADIENT_STOPS[GRADIENT_STOPS.len() - 1];
    egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

fn lerp_channel(from: u8, to: u8, fraction: f32) -> u8 {
    (from as f32 + (to as f32 - from as f32) * fraction)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Renders the visualizer bars for `app` into the available space
/// (the remaining height of the top panel). Read-only: the snapshot,
/// bar count and style come from `app`. See the module docs for the
/// repaint policy.
pub fn show(ui: &mut egui::Ui, app: &App) {
    let available = ui.available_size();
    if available.x <= 0.0 || available.y <= 0.0 || app.visualizer_bars == 0 {
        return;
    }
    let (rect, _response) = ui.allocate_exact_size(available, egui::Sense::hover());
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let bars = aggregate_bars(&app.player.spectrum_snapshot(), app.visualizer_bars);
    let painter = ui.painter();
    let slot_width = rect.width() / bars.len() as f32;
    let gap = slot_width * 0.2;
    let bar_width = (slot_width - gap).max(1.0);
    for (index, &value) in bars.iter().enumerate() {
        if value <= 0.0 {
            continue;
        }
        let bar_height = (value * rect.height()).max(1.0);
        let x = rect.left() + index as f32 * slot_width + gap / 2.0;
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - bar_height),
                egui::pos2(x + bar_width, rect.bottom()),
            ),
            egui::CornerRadius::same(2),
            bar_color(value, app.visualizer_gradient),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flache_farbe_ist_der_akzent() {
        assert_eq!(FLAT_COLOR, crate::theme::ACCENT);
    }

    #[test]
    fn flache_farbe_ist_fuer_alle_hohen_gleich() {
        assert_eq!(bar_color(0.0, false), FLAT_COLOR);
        assert_eq!(bar_color(1.0, false), FLAT_COLOR);
        assert_eq!(bar_color(0.5, false), bar_color(0.9, false));
    }

    #[test]
    fn verlauf_faehrt_zwischen_den_endpunkten() {
        assert_eq!(bar_color(0.0, true), egui::Color32::from_rgb(40, 90, 180));
        assert_eq!(bar_color(1.0, true), egui::Color32::from_rgb(230, 70, 50));
        assert_ne!(bar_color(0.5, true), bar_color(0.0, true));
        assert_ne!(bar_color(0.5, true), bar_color(1.0, true));
        // Non-finite values fall back to the lowest stop.
        assert_eq!(bar_color(f32::NAN, true), bar_color(0.0, true));
    }
}
