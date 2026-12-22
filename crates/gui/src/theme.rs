//! Central theme: single source of truth for colors, font sizes,
//! spacing, radii and dimensions of the amber redesign.
//!
//! Panels must not hardcode `Color32::from_rgb` (except for the
//! visualizer gradient stops); use the constants here instead so the
//! palette stays consistent and adjustable in one place.

use eframe::egui;

/// Window / window-frame background.
pub const BG_WINDOW: egui::Color32 = egui::Color32::from_rgb(28, 25, 21);
/// Panel background.
pub const BG_PANEL: egui::Color32 = egui::Color32::from_rgb(34, 31, 26);
/// Extreme background (visualizer, text fields).
pub const BG_EXTREME: egui::Color32 = egui::Color32::from_rgb(20, 18, 15);
/// Normal surface fill (buttons, fields).
pub const SURFACE: egui::Color32 = egui::Color32::from_rgb(47, 42, 35);
/// Raised surface fill (hover, selected non-playing rows).
pub const SURFACE_RAISED: egui::Color32 = egui::Color32::from_rgb(60, 53, 43);
/// Input field fill.
pub const FIELD: egui::Color32 = egui::Color32::from_rgb(24, 22, 19);
/// Normal border.
pub const BORDER: egui::Color32 = egui::Color32::from_rgb(74, 65, 52);
/// Strong / hover border.
pub const BORDER_STRONG: egui::Color32 = egui::Color32::from_rgb(112, 98, 74);
/// Primary text.
pub const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(243, 239, 231);
/// Secondary text (meta, status, labels).
pub const TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(206, 198, 186);
/// Muted text (hints, disabled).
pub const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(158, 149, 135);
/// Amber accent (play button, handles, flat visualizer bars).
pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(232, 180, 72);
/// Accent on hover.
pub const ACCENT_HOVER: egui::Color32 = egui::Color32::from_rgb(242, 195, 92);
/// Accent when pressed / active.
pub const ACCENT_ACTIVE: egui::Color32 = egui::Color32::from_rgb(206, 158, 58);
/// Text drawn on amber backgrounds.
pub const ACCENT_TEXT: egui::Color32 = egui::Color32::from_rgb(30, 23, 9);
/// Row of the currently playing track / station.
pub const ROW_CURRENT: egui::Color32 = egui::Color32::from_rgb(96, 68, 24);
/// Selected (not playing) row; same as [`SURFACE_RAISED`].
pub const ROW_SELECTED: egui::Color32 = SURFACE_RAISED;
/// Danger / missing file.
pub const DANGER: egui::Color32 = egui::Color32::from_rgb(232, 138, 112);
/// Status messages; same as [`TEXT_SECONDARY`].
pub const STATUS: egui::Color32 = TEXT_SECONDARY;

/// Panel heading font size.
pub const FONT_HEADING: f32 = 20.0;
/// Current track / station title font size.
pub const FONT_TITLE: f32 = 28.0;
/// Subtitle font size (genre, artist, album, position).
pub const FONT_SUBTITLE: f32 = 14.0;
/// Body font size.
pub const FONT_BODY: f32 = 14.0;

/// Default item spacing.
pub const SPACING_ITEM: egui::Vec2 = egui::vec2(10.0, 6.0);
/// Window margin.
pub const SPACING_WINDOW_MARGIN: egui::Margin = egui::Margin::symmetric(12, 8);

/// Small corner radius (e.g. close buttons).
pub const RADIUS_SM: f32 = 4.0;
/// Medium corner radius (buttons, fields, rows).
pub const RADIUS_MD: f32 = 6.0;
/// Large corner radius (visualizer frame, windows).
pub const RADIUS_LG: f32 = 8.0;

/// Table row height.
pub const ROW_HEIGHT: f32 = 28.0;
/// Toolbar button height.
pub const BUTTON_HEIGHT: f32 = 32.0;

#[cfg(test)]
#[allow(clippy::assertions_on_constants)]
mod tests {
    use super::*;

    #[test]
    fn akzent_ist_von_flaechen_und_text_unterscheidbar() {
        assert_ne!(ACCENT, SURFACE);
        assert_ne!(ACCENT, TEXT_PRIMARY);
        assert_ne!(ACCENT_TEXT, TEXT_PRIMARY);
        assert_ne!(ACCENT_HOVER, ACCENT);
        assert_ne!(ACCENT_ACTIVE, ACCENT);
    }

    #[test]
    fn ausgewahlte_und_laufende_zeile_unterscheiden_sich() {
        assert_ne!(ROW_CURRENT, ROW_SELECTED);
        assert_eq!(ROW_SELECTED, SURFACE_RAISED);
    }

    #[test]
    fn status_ist_kein_akzent() {
        assert_eq!(STATUS, TEXT_SECONDARY);
        assert_ne!(STATUS, ACCENT);
    }

    #[test]
    fn deaktiviert_ist_nicht_primär_und_überschrift_größer_als_body() {
        assert_ne!(TEXT_MUTED, TEXT_PRIMARY);
        assert!(FONT_HEADING > FONT_BODY);
        assert!(FONT_TITLE > FONT_HEADING);
        assert!(ROW_HEIGHT > 0.0 && RADIUS_MD > 0.0);
    }
}
