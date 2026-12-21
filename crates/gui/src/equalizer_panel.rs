//! EQ panel (right panel, above the settings): ten vertical sliders
//! (−12…+12 dB, frequency labels) and preset management — built-in and
//! user presets, marking a preset as the default, resetting to the
//! default, and saving / renaming / deleting user presets.
//!
//! Slider and preset changes go through `Equalizer::set_gain` and are
//! forwarded to the DSP chain via [`crate::app::App::set_eq`]. Preset
//! and default changes are persisted via
//! [`crate::app::App::persist_settings`].

use core::equalizer::Equalizer;
use core::presets::{builtin_presets, EqPreset, PresetStore};
use eframe::egui;

use crate::app::{App, STATUS_COLOR};
use crate::{heading, transport};

/// Height of the vertical slider area.
const SLIDER_HEIGHT: f32 = 150.0;
/// Fixed width of the vertical main-volume column.
const VOLUME_WIDTH: f32 = 44.0;
/// Fixed width of the stacked shuffle/repeat column.
const TOGGLE_WIDTH: f32 = 66.0;
/// Horizontal gap between slider columns.
const SLIDER_GAP: f32 = 4.0;

/// Column widths of the slider row: the ten EQ bands share the width
/// left over after the fixed volume and toggle columns, so the row
/// fills the panel width exactly — no free space between the leftmost
/// EQ band and the rightmost toggle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderLayout {
    pub band_width: f32,
    pub volume_width: f32,
    pub toggle_width: f32,
    pub gap: f32,
}

/// Computes the slider-row layout for `available_width`. The volume
/// column is wider than one EQ band (thicker main-volume slider).
pub fn slider_layout(available_width: f32) -> SliderLayout {
    let bands = Equalizer::FREQUENCIES.len() as f32;
    let reserved = VOLUME_WIDTH + TOGGLE_WIDTH + SLIDER_GAP * 11.0;
    SliderLayout {
        band_width: ((available_width - reserved) / bands).max(12.0),
        volume_width: VOLUME_WIDTH,
        toggle_width: TOGGLE_WIDTH,
        gap: SLIDER_GAP,
    }
}

/// Formats a band frequency: `31`, `62`, `125`, `250`, `500`, `1k`,
/// `2k`, `4k`, `8k`, `16k`.
pub fn format_freq(freq_hz: f32) -> String {
    if freq_hz >= 1000.0 {
        let kilohertz = freq_hz / 1000.0;
        if kilohertz.fract() == 0.0 {
            format!("{}k", kilohertz as u32)
        } else {
            format!("{kilohertz:.1}k")
        }
    } else {
        format!("{freq_hz:.0}")
    }
}

/// All presets in display order: built-in presets first, then user
/// presets.
pub fn all_presets(store: &PresetStore) -> Vec<EqPreset> {
    let mut presets = builtin_presets();
    presets.extend(store.user_presets.iter().cloned());
    presets
}

/// Looks a preset up by name, searching user presets first (so a user
/// preset shadows a built-in of the same name) and then the built-ins.
pub fn find_preset(store: &PresetStore, name: &str) -> Option<EqPreset> {
    store
        .user_presets
        .iter()
        .find(|preset| preset.name == name)
        .cloned()
        .or_else(|| {
            builtin_presets()
                .into_iter()
                .find(|preset| preset.name == name)
        })
}

/// Whether `name` denotes a user preset (as opposed to a built-in).
pub fn is_user_preset(store: &PresetStore, name: &str) -> bool {
    store.user_presets.iter().any(|preset| preset.name == name)
}

/// Saves the current `gains_db` under `name` (trimmed). Saving over an
/// existing user preset replaces its gains; built-in names and empty
/// names are rejected.
pub fn save_user_preset(
    store: &mut PresetStore,
    name: &str,
    gains_db: [f32; 10],
) -> Result<String, String> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err("Preset-Name darf nicht leer sein.".to_owned());
    }
    if builtin_presets().iter().any(|preset| preset.name == name) {
        return Err(format!(
            "„{name}“ ist ein eingebautes Preset und kann nicht überschrieben werden."
        ));
    }
    if let Some(existing) = store
        .user_presets
        .iter_mut()
        .find(|preset| preset.name == name)
    {
        existing.gains_db = gains_db;
    } else {
        store.user_presets.push(EqPreset {
            name: name.clone(),
            gains_db,
        });
    }
    Ok(name)
}

/// Renames the user preset `old_name` to `new_name` (trimmed), keeping
/// its gains and updating the default pointer when it named the old
/// preset. Unknown sources, empty names, built-in names and names
/// already taken by another user preset are rejected.
pub fn rename_user_preset(
    store: &mut PresetStore,
    old_name: &str,
    new_name: &str,
) -> Result<String, String> {
    let new_name = new_name.trim().to_owned();
    if new_name.is_empty() {
        return Err("Preset-Name darf nicht leer sein.".to_owned());
    }
    if builtin_presets()
        .iter()
        .any(|preset| preset.name == new_name)
    {
        return Err(format!("„{new_name}“ ist ein eingebautes Preset."));
    }
    if store
        .user_presets
        .iter()
        .any(|preset| preset.name != old_name && preset.name == new_name)
    {
        return Err(format!("Ein Preset namens „{new_name}“ existiert bereits."));
    }
    let Some(preset) = store
        .user_presets
        .iter_mut()
        .find(|preset| preset.name == old_name)
    else {
        return Err(format!("Preset „{old_name}“ wurde nicht gefunden."));
    };
    preset.name = new_name.clone();
    if store.default_name.as_deref() == Some(old_name) {
        store.default_name = Some(new_name.clone());
    }
    Ok(new_name)
}

/// Deletes the user preset `name`. Returns `false` (and changes
/// nothing) when there is no such user preset. Deleting the default
/// preset clears the default pointer so a reset falls back to flat.
pub fn delete_user_preset(store: &mut PresetStore, name: &str) -> bool {
    let Some(index) = store
        .user_presets
        .iter()
        .position(|preset| preset.name == name)
    else {
        return false;
    };
    store.user_presets.remove(index);
    if store.default_name.as_deref() == Some(name) {
        store.default_name = None;
    }
    true
}

/// Applies the preset called `name` to `app`: all ten gains, forwarded
/// to the player. Returns `false` and leaves the EQ untouched when the
/// name matches no preset.
pub fn apply_preset(app: &mut App, name: &str) -> bool {
    let Some(preset) = find_preset(&app.preset_store, name) else {
        return false;
    };
    for (band, gain) in preset.gains_db.iter().enumerate() {
        app.eq.set_gain(band, *gain);
    }
    app.set_eq();
    app.selected_preset = Some(preset.name.clone());
    true
}

/// Restores `app`'s EQ to the default preset, or to flat when there is
/// no (known) default, and forwards the result to the player.
pub fn reset_to_default(app: &mut App) {
    app.preset_store.reset(&mut app.eq);
    app.set_eq();
    app.selected_preset = app
        .preset_store
        .default_name
        .clone()
        .filter(|name| find_preset(&app.preset_store, name).is_some());
}

/// Marks the currently selected preset as the default and persists it.
/// No-op when no preset is selected.
pub fn mark_selected_as_default(app: &mut App) {
    let Some(name) = app.selected_preset.clone() else {
        return;
    };
    app.preset_store.default_name = Some(name.clone());
    if app.persist_settings() {
        app.eq_status = Some(format!("„{name}“ als Standard markiert."));
    } else {
        // `persist_settings` already recorded the underlying error in
        // `settings_status`; report the failure here too instead of
        // claiming success.
        app.eq_status = Some(format!(
            "„{name}“ konnte nicht als Standard gespeichert werden."
        ));
    }
}

/// Renders the EQ panel for `app`.
pub fn show(ui: &mut egui::Ui, app: &mut App, state: &core::player::PlayerState) {
    heading::show(ui, "Equalizer");

    show_preset_selector(ui, app);
    ui.add_space(4.0);
    show_sliders(ui, app, state);
    ui.add_space(6.0);
    show_preset_management(ui, app);

    if let Some(status) = &app.eq_status {
        ui.colored_label(STATUS_COLOR, status.as_str());
    }
}

fn show_preset_selector(ui: &mut egui::Ui, app: &mut App) {
    let before = app.selected_preset.clone();
    ui.horizontal(|ui| {
        ui.label("Preset:");
        let selected_text = app
            .selected_preset
            .clone()
            .unwrap_or_else(|| "— angepasst".to_owned());
        egui::ComboBox::from_id_salt("eq-preset")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut app.selected_preset,
                    Option::<String>::None,
                    "— angepasst",
                );
                for preset in all_presets(&app.preset_store) {
                    ui.selectable_value(
                        &mut app.selected_preset,
                        Some(preset.name.clone()),
                        preset.name,
                    );
                }
            });
    });
    // Apply only when the selection actually changed to a real preset;
    // the ComboBox itself only updates the stored name.
    if app.selected_preset != before {
        if let Some(name) = app.selected_preset.clone() {
            if !apply_preset(app, &name) {
                app.selected_preset = None;
                app.eq_status = Some(format!("Preset „{name}“ wurde nicht gefunden."));
            }
        } else {
            app.eq_status = None;
        }
    }

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                app.selected_preset.is_some(),
                egui::Button::new("Als Standard markieren"),
            )
            .clicked()
        {
            mark_selected_as_default(app);
        }
        if ui.button("Zurücksetzen").clicked() {
            reset_to_default(app);
            app.eq_status = Some("Auf Standard zurückgesetzt.".to_owned());
        }
    });
    if let Some(default) = &app.preset_store.default_name {
        ui.label(format!("Standard: {default}"));
    }
}

fn show_sliders(ui: &mut egui::Ui, app: &mut App, state: &core::player::PlayerState) {
    // Distribute the panel width over the ten EQ bands, the vertical
    // main-volume column and the stacked shuffle/repeat column, so
    // no large free area remains on either side of the row.
    let layout = slider_layout(ui.available_width());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(layout.gap, 4.0);
        for band in 0..Equalizer::FREQUENCIES.len() {
            let freq = Equalizer::FREQUENCIES[band];
            ui.vertical(|ui| {
                let mut gain = app.eq.gains_db[band];
                let response = ui
                    .allocate_ui(egui::vec2(layout.band_width, SLIDER_HEIGHT), |ui| {
                        ui.add(
                            egui::Slider::new(&mut gain, -12.0..=12.0)
                                .vertical()
                                .show_value(false)
                                .text("dB"),
                        )
                    })
                    .inner;
                if response.changed() {
                    app.eq.set_gain(band, gain);
                    app.set_eq();
                    // A manual tweak no longer matches the selected preset.
                    app.selected_preset = None;
                }
                ui.label(format!("{gain:+.0}"));
                ui.label(format_freq(freq));
            });
        }
        // Main volume directly right of the EQ, then shuffle/repeat
        // stacked next to it.
        transport::show_volume_column(ui, app, state, layout.volume_width, SLIDER_HEIGHT);
        transport::show_mode_toggles(ui, app, state, layout.toggle_width, SLIDER_HEIGHT);
    });
}

fn show_preset_management(ui: &mut egui::Ui, app: &mut App) {
    ui.label("Eigenes Preset");
    ui.horizontal(|ui| {
        ui.label("Name:");
        ui.text_edit_singleline(&mut app.new_preset_name);
        if ui.button("Speichern").clicked() {
            match save_user_preset(&mut app.preset_store, &app.new_preset_name, app.eq.gains_db) {
                Ok(name) => {
                    app.new_preset_name.clear();
                    app.selected_preset = Some(name.clone());
                    if app.persist_settings() {
                        app.eq_status = Some(format!("Preset „{name}“ gespeichert."));
                    } else {
                        app.eq_status =
                            Some(format!("Preset „{name}“ konnte nicht gespeichert werden."));
                    }
                }
                Err(error) => app.eq_status = Some(error),
            }
        }
    });

    let selected_user = app
        .selected_preset
        .clone()
        .filter(|name| is_user_preset(&app.preset_store, name));
    ui.horizontal(|ui| {
        ui.label("Umbenennen:");
        ui.text_edit_singleline(&mut app.rename_preset_name);
        if ui
            .add_enabled(selected_user.is_some(), egui::Button::new("Umbenennen"))
            .clicked()
        {
            if let Some(old_name) = selected_user.clone() {
                match rename_user_preset(&mut app.preset_store, &old_name, &app.rename_preset_name)
                {
                    Ok(new_name) => {
                        app.selected_preset = Some(new_name.clone());
                        app.rename_preset_name = new_name.clone();
                        if app.persist_settings() {
                            app.eq_status = Some(format!("Preset in „{new_name}“ umbenannt."));
                        } else {
                            app.eq_status = Some(format!(
                                "Die Umbenennung in „{new_name}“ konnte nicht gespeichert werden."
                            ));
                        }
                    }
                    Err(error) => app.eq_status = Some(error),
                }
            }
        }
    });

    ui.horizontal(|ui| {
        // The delete confirmation is a second click on a labelled button
        // so a stray press cannot drop a preset.
        if app.confirm_delete_preset {
            if let Some(name) = &selected_user {
                ui.label(format!("„{name}“ wirklich löschen?"));
                if ui.button("Ja, löschen").clicked()
                    && delete_user_preset(&mut app.preset_store, name)
                {
                    app.confirm_delete_preset = false;
                    app.selected_preset = None;
                    if app.persist_settings() {
                        app.eq_status = Some(format!("Preset „{name}“ gelöscht."));
                    } else {
                        app.eq_status = Some(format!(
                            "Das Löschen von „{name}“ konnte nicht gespeichert werden."
                        ));
                    }
                }
                if ui.button("Abbrechen").clicked() {
                    app.confirm_delete_preset = false;
                }
            } else {
                app.confirm_delete_preset = false;
            }
        } else if ui
            .add_enabled(selected_user.is_some(), egui::Button::new("Löschen"))
            .clicked()
        {
            app.confirm_delete_preset = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with_user(name: &str, gains: [f32; 10]) -> PresetStore {
        PresetStore {
            user_presets: vec![EqPreset {
                name: name.to_owned(),
                gains_db: gains,
            }],
            default_name: None,
        }
    }

    #[test]
    fn slider_layout_fuellt_die_breite_und_macht_lautstaerke_dicker() {
        let layout = slider_layout(400.0);
        // 10 EQ bands + volume column + toggle column = 11 gaps.
        let total = layout.band_width * Equalizer::FREQUENCIES.len() as f32
            + layout.volume_width
            + layout.toggle_width
            + layout.gap * 11.0;
        assert!((total - 400.0).abs() < 0.01, "keine Freifläche: {total}");
        assert!(
            layout.volume_width > layout.band_width,
            "Hauptlautstärke dicker als EQ-Regler"
        );
        assert!(layout.toggle_width >= 40.0);
    }

    #[test]
    fn toggle_spalte_ist_um_50_prozent_breiter() {
        assert_eq!(slider_layout(400.0).toggle_width, 66.0);
    }

    #[test]
    fn slider_layout_verteilt_mehr_breite_auf_die_eq_baender() {
        assert!(slider_layout(500.0).band_width > slider_layout(300.0).band_width);
        // Festbreiten bleiben, nur die EQ-Bänder wachsen.
        assert_eq!(
            slider_layout(500.0).volume_width,
            slider_layout(300.0).volume_width
        );
        assert_eq!(
            slider_layout(500.0).toggle_width,
            slider_layout(300.0).toggle_width
        );
    }

    #[test]
    fn format_freq_beschriftet_alle_zehn_baender() {
        let labels: Vec<String> = Equalizer::FREQUENCIES
            .iter()
            .map(|&freq| format_freq(freq))
            .collect();
        assert_eq!(
            labels,
            ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"]
        );
    }

    #[test]
    fn all_presets_listet_eingebaute_vor_eigenen() {
        let mut store = PresetStore::default();
        store.user_presets.push(EqPreset {
            name: "Mein".to_owned(),
            gains_db: [0.0; 10],
        });
        let presets = all_presets(&store);
        let names: Vec<&str> = presets.iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(names, ["Flat", "Bass+", "Treble+", "Pop", "Rock", "Mein"]);
    }

    #[test]
    fn find_preset_sucht_eigene_vor_eingebauten() {
        let store = store_with_user("Flat", [3.0; 10]);
        let found = find_preset(&store, "Flat").expect("Flat should be found");
        assert_eq!(found.gains_db, [3.0; 10], "user preset shadows the builtin");
        assert_eq!(
            find_preset(&store, "Rock").map(|preset| preset.name),
            Some("Rock".to_owned())
        );
        assert!(find_preset(&store, "GibtEsNicht").is_none());
    }

    #[test]
    fn speichern_erzeugt_neues_preset_und_trimmt_den_namen() {
        let mut store = PresetStore::default();
        let name = save_user_preset(&mut store, "  Mein  ", [1.0; 10]).expect("should save");
        assert_eq!(name, "Mein");
        assert_eq!(store.user_presets.len(), 1);
        assert_eq!(store.user_presets[0].gains_db, [1.0; 10]);
    }

    #[test]
    fn speichern_ueberschreibt_eigenes_preset_mit_gleichem_namen() {
        let mut store = store_with_user("Mein", [1.0; 10]);
        save_user_preset(&mut store, "Mein", [2.0; 10]).expect("overwrite should work");
        assert_eq!(store.user_presets.len(), 1);
        assert_eq!(store.user_presets[0].gains_db, [2.0; 10]);
    }

    #[test]
    fn speichern_lehnt_leeren_und_eingebauten_namen_ab() {
        let mut store = PresetStore::default();
        assert!(save_user_preset(&mut store, "   ", [0.0; 10]).is_err());
        assert!(save_user_preset(&mut store, "Rock", [0.0; 10]).is_err());
        assert!(store.user_presets.is_empty());
    }

    #[test]
    fn umbenennen_aendert_namen_und_standardzeiger() {
        let mut store = store_with_user("Alt", [1.0; 10]);
        store.default_name = Some("Alt".to_owned());
        let new_name = rename_user_preset(&mut store, "Alt", "Neu").expect("rename should work");
        assert_eq!(new_name, "Neu");
        assert_eq!(store.user_presets[0].name, "Neu");
        assert_eq!(store.default_name.as_deref(), Some("Neu"));
    }

    #[test]
    fn umbenennen_lehnt_duplikat_eingebauten_und_unbekannten_quellnamen_ab() {
        let mut store = store_with_user("Alt", [1.0; 10]);
        store.user_presets.push(EqPreset {
            name: "Andere".to_owned(),
            gains_db: [0.0; 10],
        });
        assert!(rename_user_preset(&mut store, "Alt", "Andere").is_err());
        assert!(rename_user_preset(&mut store, "Alt", "Pop").is_err());
        assert!(rename_user_preset(&mut store, "Alt", "  ").is_err());
        assert!(rename_user_preset(&mut store, "Fehlt", "Neu").is_err());
        assert_eq!(store.user_presets[0].name, "Alt");
    }

    #[test]
    fn loeschen_entfernt_preset_und_raeumt_standard_auf() {
        let mut store = store_with_user("Mein", [1.0; 10]);
        store.default_name = Some("Mein".to_owned());
        assert!(delete_user_preset(&mut store, "Mein"));
        assert!(store.user_presets.is_empty());
        assert_eq!(store.default_name, None);
        assert!(!delete_user_preset(&mut store, "Mein"));
    }

    #[test]
    fn loeschen_eines_anderen_presets_laesst_den_standard_unberuehrt() {
        let mut store = store_with_user("Standard", [1.0; 10]);
        store.user_presets.push(EqPreset {
            name: "Anderes".to_owned(),
            gains_db: [0.0; 10],
        });
        store.default_name = Some("Standard".to_owned());
        assert!(delete_user_preset(&mut store, "Anderes"));
        assert_eq!(store.default_name.as_deref(), Some("Standard"));
    }
}
