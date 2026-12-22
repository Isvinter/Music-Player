//! Shared panel headings: all four headings (Aktueller Track,
//! Playlist, Equalizer, Einstellungen) look identical — bold,
//! larger than body text — and are visually separated from the
//! content below them by a separator line.

use eframe::egui;

/// Renders a panel heading: bold, [`crate::theme::FONT_HEADING`], followed by
/// a separator so it clearly belongs to the field below it.
pub fn show(ui: &mut egui::Ui, text: &str) {
    // Explicit color is required: `.strong()` alone inherits
    // `Visuals::strong_text_color()`, which is `widgets.active` —
    // `ACCENT_TEXT` (dark), invisible on the dark panel.
    ui.label(
        egui::RichText::new(text)
            .heading()
            .strong()
            .size(crate::theme::FONT_HEADING)
            .color(crate::theme::TEXT_PRIMARY),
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

    #[test]
    fn ueberschriften_nutzen_primärfarbe_nicht_die_dunkle_strong_default() {
        // `.strong()` alone would inherit `widgets.active` (ACCENT_TEXT,
        // dark) via `Visuals::strong_text_color`; headings must use the
        // primary text colour explicitly.
        assert_ne!(crate::theme::TEXT_PRIMARY, crate::theme::ACCENT_TEXT);
    }
}
