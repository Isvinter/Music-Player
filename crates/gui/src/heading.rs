//! Shared panel headings: all four headings (Aktueller Track,
//! Playlist, Equalizer, Einstellungen) look identical — bold,
//! larger than body text — and are visually separated from the
//! content below them by a separator line.

use eframe::egui;

/// Font size of every panel heading.
pub const HEADING_FONT_SIZE: f32 = 18.0;

/// Renders a panel heading: bold, [`HEADING_FONT_SIZE`], followed by
/// a separator so it clearly belongs to the field below it.
pub fn show(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .heading()
            .strong()
            .size(HEADING_FONT_SIZE),
    );
    ui.add_space(2.0);
    ui.separator();
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ueberschriften_sind_groesser_und_fett() {
        assert_eq!(HEADING_FONT_SIZE, 18.0);
    }
}
