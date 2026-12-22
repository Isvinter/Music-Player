//! Visualizer (top panel): FFT bars from the latest spectrum snapshot.
//!
//! The snapshot from [`core::player::Player::spectrum_snapshot`] (1024
//! normalized values, bin 0 = DC) is aggregated into the configured
//! number of bars — 16, 32 or 64, see
//! [`crate::settings_panel::VISUALIZER_BAR_CHOICES`] — with a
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

/// Clamps a spectrum value to `0.0..=1.0`; non-finite values become
/// `0.0`. Snapshots are already normalized, this only guards against
/// engines that return anything else.
fn sanitize(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Aggregates `snapshot` into `bars` values with a logarithmic
/// frequency distribution, taking the maximum of each bar's FFT bins.
///
/// Bin 0 (DC) is skipped and the remaining bins are partitioned
/// exponentially from bin 1 to the last bin, so every bar covers at
/// least one bin (each bin exactly once when there are at least as
/// many bins as bars). Returns an empty vector for `bars == 0`, and
/// all zeros for an empty snapshot.
pub fn aggregate_bars(snapshot: &[f32], bars: usize) -> Vec<f32> {
    if bars == 0 {
        return Vec::new();
    }
    if snapshot.is_empty() {
        return vec![0.0; bars];
    }
    if snapshot.len() == 1 {
        return vec![sanitize(snapshot[0]); bars];
    }
    let first = 1usize;
    let last = snapshot.len();
    let ratio = last as f32 / first as f32;
    // Boundaries of the partition, starting at `first` and ending at
    // `last`. With at least as many bins as bars they are strictly
    // increasing, reserving one bin per remaining bar; with more bars
    // than bins they may repeat, and the shared bin is reused.
    let mut boundaries = Vec::with_capacity(bars + 1);
    boundaries.push(first);
    for index in 1..bars {
        let ideal = (first as f32 * ratio.powf(index as f32 / bars as f32)).round() as usize;
        let previous = *boundaries.last().expect("first boundary pushed");
        let next = if bars <= last - first {
            ideal.max(previous + 1).min(last - (bars - index))
        } else {
            ideal.min(last - 1)
        };
        boundaries.push(next);
    }
    boundaries.push(last);
    (0..bars)
        .map(|index| {
            let (start, end) = (boundaries[index], boundaries[index + 1]);
            if end > start {
                snapshot[start..end]
                    .iter()
                    .map(|&value| sanitize(value))
                    .fold(0.0, f32::max)
            } else {
                // Degenerate (more bars than bins): reuse the shared bin.
                sanitize(snapshot[start])
            }
        })
        .collect()
}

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
    fn aggregation_leeres_spektrum_gibt_null_balken() {
        assert_eq!(aggregate_bars(&[], 16), vec![0.0; 16]);
        assert_eq!(aggregate_bars(&[], 0), Vec::<f32>::new());
    }

    #[test]
    fn aggregation_null_balken_gibt_leeres_ergebnis() {
        assert_eq!(aggregate_bars(&[0.5; 1024], 0), Vec::<f32>::new());
    }

    #[test]
    fn aggregation_flaches_spektrum_gibt_gleiche_balken() {
        assert_eq!(aggregate_bars(&[0.5; 1024], 16), vec![0.5; 16]);
        assert_eq!(aggregate_bars(&[0.5; 1024], 32), vec![0.5; 32]);
        assert_eq!(aggregate_bars(&[0.5; 1024], 64), vec![0.5; 64]);
    }

    #[test]
    fn aggregation_nimmt_maximum_und_ueberspringt_dc_bin() {
        // 4 Bins, 2 Balken: Grenzen [1, 2, 4] — Balken 0 = Bin 1,
        // Balken 1 = Bins 2..4. Der DC-Bin 0 (1.0) wird ignoriert.
        assert_eq!(aggregate_bars(&[1.0, 0.2, 0.9, 0.1], 2), vec![0.2, 0.9]);
    }

    #[test]
    fn aggregation_ein_bin_gibt_diesen_wert_fuer_alle_balken() {
        assert_eq!(aggregate_bars(&[0.7], 4), vec![0.7; 4]);
    }

    #[test]
    fn aggregation_klammert_und_saeubert_werte() {
        // Grenzen wie oben: Balken 0 = Bin 1 (NaN -> 0), Balken 1 =
        // Bins 2..4 (1.7 -> 1.0, -0.5 -> 0.0).
        assert_eq!(
            aggregate_bars(&[0.0, f32::NAN, 1.7, -0.5], 2),
            vec![0.0, 1.0]
        );
    }

    #[test]
    fn aggregation_logarithmisch_peak_nur_in_einem_balk() {
        let mut low_peak = vec![0.0; 1024];
        low_peak[1] = 0.8;
        let bars = aggregate_bars(&low_peak, 16);
        assert_eq!(bars.len(), 16);
        assert_eq!(bars[0], 0.8);
        assert!(
            bars[1..].iter().all(|&value| value == 0.0),
            "low-frequency peak must only appear in the first bar: {bars:?}"
        );

        let mut high_peak = vec![0.0; 1024];
        high_peak[1000] = 0.9;
        let bars = aggregate_bars(&high_peak, 32);
        assert_eq!(bars.len(), 32);
        assert_eq!(*bars.last().unwrap(), 0.9);
        assert!(
            bars[..bars.len() - 1].iter().all(|&value| value == 0.0),
            "high-frequency peak must only appear in the last bar: {bars:?}"
        );
    }

    #[test]
    fn aggregation_mehr_balken_als_bins_erzeugt_trotzdem_jeden_balk() {
        let bars = aggregate_bars(&[0.0, 0.3, 0.6, 0.9], 16);
        assert_eq!(bars.len(), 16);
        assert!(bars.iter().all(|&value| (0.0..=0.9).contains(&value)));
        // Jeder Bin gehoert zu mindestens einem Balk, das Maximum
        // des Spektrums taucht also irgendwo auf.
        assert_eq!(bars.iter().copied().fold(0.0, f32::max), 0.9);
    }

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
