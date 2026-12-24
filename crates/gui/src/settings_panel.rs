//! Settings panel (right panel, below the EQ): visualizer bar count
//! and style, remember-volume, and the audio-device status line. The
//! single source of truth is [`crate::app::App`]'s fields; they are
//! persisted by [`crate::app::App::persist_settings`].

use core::settings::VISUALIZER_BAR_CHOICES;
use eframe::egui;

use crate::app::App;
use crate::heading;
use crate::theme;

/// A selectable settings button: amber fill with dark text when
/// selected, surface fill with primary text otherwise.
fn selection_button(selected: bool, text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::selectable(
        selected,
        egui::RichText::new(text.into()).color(if selected {
            theme::ACCENT_TEXT
        } else {
            theme::TEXT_PRIMARY
        }),
    )
    .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT))
    .corner_radius(theme::RADIUS_MD)
    .fill(if selected {
        theme::ACCENT
    } else {
        theme::SURFACE
    })
}

/// Renders the settings panel for `app` using the snapshot `state`
/// (already fetched once via `Player::state()` for this frame). Every
/// change is persisted immediately via [`crate::app::App::persist_settings`].
pub fn show(ui: &mut egui::Ui, app: &mut App, state: &core::player::PlayerState) {
    heading::show(ui, "Einstellungen");

    ui.label(
        egui::RichText::new("Visualisierung")
            .strong()
            .color(theme::TEXT_PRIMARY),
    );
    ui.horizontal(|ui| {
        ui.label("Balken:");
        for bars in VISUALIZER_BAR_CHOICES {
            if ui
                .add(selection_button(
                    app.visualizer_bars == bars,
                    bars.to_string(),
                ))
                .clicked()
                && app.visualizer_bars != bars
            {
                app.visualizer_bars = bars;
                app.persist_settings();
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Stil:");
        if ui
            .add(selection_button(
                !app.visualizer_gradient,
                "flach".to_owned(),
            ))
            .clicked()
            && app.visualizer_gradient
        {
            app.visualizer_gradient = false;
            app.persist_settings();
        }
        if ui
            .add(selection_button(
                app.visualizer_gradient,
                "Verlauf".to_owned(),
            ))
            .clicked()
            && !app.visualizer_gradient
        {
            app.visualizer_gradient = true;
            app.persist_settings();
        }
    });

    if ui
        .checkbox(&mut app.remember_volume, "Lautstärke merken")
        .changed()
    {
        app.last_volume = state.volume;
        app.persist_settings();
    }
    if app.remember_volume {
        ui.label(
            egui::RichText::new(format!(
                "Aktuelle Lautstärke: {} %",
                (state.volume.clamp(0.0, 1.0) * 100.0).round() as u32
            ))
            .color(theme::TEXT_SECONDARY),
        );
    }

    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(if app.has_output_device {
            "Audioausgabe: verfügbar"
        } else {
            "Audioausgabe: kein Gerät (Geräte-Engine ersetzt durch Null-Engine)"
        })
        .color(theme::TEXT_SECONDARY),
    );

    if let Some(status) = &app.settings_status {
        ui.colored_label(crate::theme::STATUS, status.as_str());
    }
}
