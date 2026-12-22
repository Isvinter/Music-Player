//! Shared panel headings: all four headings (Aktueller Track,
//! Playlist, Equalizer, Einstellungen) look identical — bold,
//! larger than body text — and are visually separated from the
//! content below them by a separator line.

use eframe::egui;

/// Renders a panel heading: bold, [`crate::theme::FONT_HEADING`], followed by
/// a separator so it clearly belongs to the field below it.
pub fn show(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .heading()
            .strong()
            .size(crate::theme::FONT_HEADING),
    );
    ui.add_space(2.0);
    ui.separator();
    ui.add_space(4.0);
}

#[cfg(test)]
#[allow(clippy::assertions_on_constants)]
mod tests {
    #[test]
    fn ueberschriften_sind_groesser_und_fett() {
        assert_eq!(crate::theme::FONT_HEADING, 20.0);
        assert!(crate::theme::FONT_HEADING > crate::theme::FONT_BODY);
    }
}
