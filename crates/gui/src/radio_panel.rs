//! Radio panel (bottom panel, radio view): manually entered MP3
//! stream stations.
//!
//! Stations are added and edited through dialogs validated with
//! [`core::radio::validate_station`], and every change is persisted
//! with [`RadioStore::save`] (atomic). A single click selects a row;
//! a double-click starts playback via [`App::play_station_at`]. The
//! ✕ button removes a station. No drag-and-drop reordering and no
//! multi-selection in this version.

use core::player::PlayerState;
use core::radio::{validate_station, RadioStation, RadioValidationError};
use eframe::egui;

use crate::app::App;
use crate::theme;

/// Row height (sans inter-row spacing) used by the list.
const ROW_HEIGHT: f32 = crate::theme::ROW_HEIGHT;
/// Fixed column widths; only the name column stretches.
const GENRE_WIDTH: f32 = 160.0;
const URL_WIDTH: f32 = 360.0;
const REMOVE_WIDTH: f32 = 36.0;
/// Allowance reserved for the vertical scrollbar of the station
/// list, so `name_width` computed outside the `ScrollArea` also
/// fits its inner viewport when the list scrolls.
const SCROLLBAR_ALLOWANCE: f32 = 12.0;
/// Inner horizontal margins of a row `Frame` (`Margin::symmetric(4, 0)`),
/// reserved in `name_width` so the ✕ column is not clipped by the
/// `ScrollArea` viewport.
const FRAME_MARGIN_ALLOWANCE: f32 = 8.0;

fn or_dash(value: &Option<String>) -> String {
    value
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("—")
        .to_owned()
}

/// German status text for a [`RadioValidationError`].
fn validation_message(error: RadioValidationError) -> &'static str {
    match error {
        RadioValidationError::EmptyName => "Name darf nicht leer sein.",
        RadioValidationError::EmptyUrl => "URL darf nicht leer sein.",
        RadioValidationError::InvalidScheme => "URL muss mit http:// oder https:// beginnen.",
        RadioValidationError::DuplicateUrl => "URL ist bereits vorhanden.",
    }
}

/// Renders a truncated text cell of exactly `width` and [`ROW_HEIGHT`]
/// and returns a response covering the *whole cell*, like the playlist
/// panel's `text_cell`, so clicking the empty part of a column still
/// counts as a click on the row.
fn text_cell(ui: &mut egui::Ui, width: f32, rich: egui::RichText) -> egui::Response {
    ui.allocate_ui(egui::vec2(width, ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.set_height(ROW_HEIGHT);
        let response = ui.interact(
            ui.max_rect(),
            ui.unique_id().with("radio_text_cell"),
            egui::Sense::click(),
        );
        ui.add(
            egui::Label::new(rich)
                .sense(egui::Sense::hover())
                .selectable(false)
                .truncate(),
        );
        response
    })
    .inner
}

fn header_cell(ui: &mut egui::Ui, width: f32, text: &str) {
    ui.allocate_ui(egui::vec2(width, ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.label(
            egui::RichText::new(text)
                .strong()
                .color(theme::TEXT_SECONDARY),
        );
    });
}

fn show_header(ui: &mut egui::Ui, name_width: f32) {
    ui.horizontal(|ui| {
        header_cell(ui, name_width, "Sender");
        header_cell(ui, GENRE_WIDTH, "Genre");
        header_cell(ui, URL_WIDTH, "Stream-URL");
        header_cell(ui, REMOVE_WIDTH, "");
    });
}

fn show_toolbar(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        if ui.button("Sender hinzufügen").clicked() {
            app.radio_name = String::new();
            app.radio_url = String::new();
            app.radio_genre = String::new();
            app.show_add_radio = true;
        }
        if ui
            .add_enabled(
                app.radios.get(app.selected_radio).is_some(),
                egui::Button::new("Bearbeiten"),
            )
            .clicked()
        {
            if let Some(station) = app.radios.get(app.selected_radio).cloned() {
                app.radio_name = station.name.clone();
                app.radio_url = station.url.clone();
                app.radio_genre = station.genre.unwrap_or_default();
                app.edit_radio_index = Some(app.selected_radio);
                app.show_edit_radio = true;
            }
        }
    });
}

/// Removes the station at `index`, shifting `selected_radio` down
/// when it pointed past the end, and persists the result.
fn remove_station(app: &mut App, index: usize) {
    let Some(station) = app.radios.get(index).cloned() else {
        return;
    };
    app.radios.remove(index);
    if app.selected_radio >= app.radios.len() {
        app.selected_radio = app.radios.len().saturating_sub(1);
    }
    if app.persist_radios() {
        app.radio_status = Some(format!("Sender „{}“ gelöscht.", station.name));
    }
}

/// Validates the add/edit dialog buffers against `app.radios`,
/// excluding `exclude` (the station being edited, if any).
fn validate_buffers(
    app: &App,
    exclude: Option<&RadioStation>,
) -> Result<(String, String, Option<String>), RadioValidationError> {
    validate_station(
        &app.radio_name,
        &app.radio_url,
        &app.radio_genre,
        &app.radios,
        exclude.map(|station| station.id),
    )
}

fn show_dialogs(ui: &mut egui::Ui, app: &mut App) {
    // `Window::open` holds a mutable borrow of its flag while `show`
    // runs, so button handlers request closing via a separate flag
    // and the App flag is updated after the window returns (same
    // pattern as the playlist dialogs).
    if app.show_add_radio {
        let mut open = true;
        let mut request_close = false;
        egui::Window::new("Sender hinzufügen")
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label("Name:");
                ui.add(egui::TextEdit::singleline(&mut app.radio_name).hint_text("Name"));
                ui.label("URL:");
                ui.add(
                    egui::TextEdit::singleline(&mut app.radio_url)
                        .hint_text("https://…/stream.mp3"),
                );
                ui.label("Genre:");
                ui.add(
                    egui::TextEdit::singleline(&mut app.radio_genre).hint_text("Genre (optional)"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Abbrechen").clicked() {
                        request_close = true;
                    }
                    if ui.button("Speichern").clicked() {
                        match validate_buffers(app, None::<&RadioStation>) {
                            Err(error) => {
                                app.radio_status = Some(validation_message(error).to_owned());
                            }
                            Ok((name, url, genre)) => {
                                app.radios.push(RadioStation::new(name.clone(), url, genre));
                                app.selected_radio = app.radios.len() - 1;
                                if app.persist_radios() {
                                    app.radio_status =
                                        Some(format!("Sender „{name}“ hinzugefügt."));
                                }
                                request_close = true;
                            }
                        }
                    }
                });
            });
        app.show_add_radio = open && !request_close;
    }

    if app.show_edit_radio {
        let edit_index = app.edit_radio_index;
        let valid = edit_index.is_some_and(|index| app.radios.get(index).is_some());
        if !valid {
            app.show_edit_radio = false;
            app.edit_radio_index = None;
        } else {
            let index = edit_index.expect("validity checked above");
            let mut open = true;
            let mut request_close = false;
            egui::Window::new("Sender bearbeiten")
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label("Name:");
                    ui.add(egui::TextEdit::singleline(&mut app.radio_name).hint_text("Name"));
                    ui.label("URL:");
                    ui.add(
                        egui::TextEdit::singleline(&mut app.radio_url)
                            .hint_text("https://…/stream.mp3"),
                    );
                    ui.label("Genre:");
                    ui.add(
                        egui::TextEdit::singleline(&mut app.radio_genre)
                            .hint_text("Genre (optional)"),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Abbrechen").clicked() {
                            request_close = true;
                        }
                        if ui.button("Speichern").clicked() {
                            let exclude = app.radios.get(index);
                            match validate_buffers(app, exclude) {
                                Err(error) => {
                                    app.radio_status = Some(validation_message(error).to_owned());
                                }
                                Ok((name, url, genre)) => {
                                    if let Some(station) = app.radios.get_mut(index) {
                                        station.name = name.clone();
                                        station.url = url;
                                        station.genre = genre;
                                    }
                                    app.selected_radio = index;
                                    if app.persist_radios() {
                                        app.radio_status =
                                            Some(format!("Sender „{name}“ gespeichert."));
                                    }
                                    request_close = true;
                                }
                            }
                        }
                    });
                });
            app.show_edit_radio = open && !request_close;
            if !app.show_edit_radio {
                app.edit_radio_index = None;
            }
        }
    }
}

/// Renders the radio panel into `ui`: toolbar, optional status and
/// the station list.
pub fn show(ui: &mut egui::Ui, app: &mut App, state: &PlayerState) {
    if app.selected_radio >= app.radios.len() {
        app.selected_radio = app.radios.len().saturating_sub(1);
    }

    // No panel heading here: the bottom-panel tabs already name
    // this view (and carry the heading font size).
    show_toolbar(ui, app);

    if let Some(status) = &app.radio_status {
        ui.colored_label(crate::theme::STATUS, status.as_str());
    }

    let current_id = state.current_station.as_ref().map(|station| station.id);
    let spacing = ui.spacing().item_spacing.x;
    let name_width = (ui.available_width()
        - SCROLLBAR_ALLOWANCE
        - FRAME_MARGIN_ALLOWANCE
        - GENRE_WIDTH
        - URL_WIDTH
        - REMOVE_WIDTH
        - 3.0 * spacing)
        .max(80.0);
    show_header(ui, name_width);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if app.radios.is_empty() {
                // Fill the remaining height: without a space-taking
                // widget the panel's Frame rect shrinks to the content
                // height, and egui stores that as the panel's persisted
                // size, collapsing it to its minimum on the next frame.
                ui.label("Keine Radiosender. Lege einen neuen Sender an.");
                return;
            }
            let mut pending_select: Option<usize> = None;
            let mut pending_play: Option<usize> = None;
            let mut pending_remove: Option<usize> = None;
            for (index, station) in app.radios.iter().enumerate() {
                let is_selected = app.selected_radio == index;
                let is_current = current_id == Some(station.id);
                let mut frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 0));
                if is_current {
                    frame = frame.fill(theme::ROW_CURRENT);
                } else if is_selected {
                    frame = frame.fill(theme::ROW_SELECTED);
                }
                frame.show(ui, |ui| {
                    ui.set_height(ROW_HEIGHT);
                    ui.horizontal(|ui| {
                        let mut name_rich = egui::RichText::new(&station.name);
                        if is_selected || is_current {
                            name_rich = name_rich.strong().color(theme::TEXT_PRIMARY);
                        }
                        let name_response = text_cell(ui, name_width, name_rich);
                        let genre_response = text_cell(
                            ui,
                            GENRE_WIDTH,
                            egui::RichText::new(or_dash(&station.genre))
                                .color(theme::TEXT_SECONDARY),
                        );
                        let url_response = text_cell(
                            ui,
                            URL_WIDTH,
                            egui::RichText::new(&station.url).color(theme::TEXT_SECONDARY),
                        );
                        let remove_response = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("✕").color(theme::TEXT_PRIMARY),
                                )
                                .fill(theme::SURFACE)
                                .stroke(egui::Stroke::new(1.0, theme::BORDER_STRONG))
                                .min_size(egui::vec2(28.0, 24.0))
                                .corner_radius(theme::RADIUS_SM),
                            )
                            .on_hover_text("Löschen");
                        let clicked = name_response.clicked()
                            || genre_response.clicked()
                            || url_response.clicked();
                        let double_clicked = name_response.double_clicked()
                            || genre_response.double_clicked()
                            || url_response.double_clicked();
                        if double_clicked {
                            pending_play = Some(index);
                        } else if clicked {
                            pending_select = Some(index);
                        }
                        if remove_response.clicked() {
                            pending_remove = Some(index);
                        }
                    });
                });
                ui.add_space(ui.spacing().item_spacing.y);
            }
            if let Some(index) = pending_remove {
                remove_station(app, index);
            } else if let Some(index) = pending_play {
                app.play_station_at(index);
            } else if let Some(index) = pending_select {
                app.selected_radio = index;
            }
        });

    show_dialogs(ui, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeilenhoehe_kommt_aus_dem_theme() {
        assert_eq!(ROW_HEIGHT, crate::theme::ROW_HEIGHT);
        assert_eq!(ROW_HEIGHT, 28.0);
    }

    #[test]
    fn or_dash_ersetzt_fehltende_genres() {
        assert_eq!(or_dash(&None), "—");
        assert_eq!(or_dash(&Some("  ".to_owned())), "—");
        assert_eq!(or_dash(&Some("Pop".to_owned())), "Pop");
    }

    #[test]
    fn validierungsfehler_werden_deutsch_uebersetzt() {
        assert_eq!(
            validation_message(RadioValidationError::EmptyName),
            "Name darf nicht leer sein."
        );
        assert_eq!(
            validation_message(RadioValidationError::EmptyUrl),
            "URL darf nicht leer sein."
        );
        assert_eq!(
            validation_message(RadioValidationError::InvalidScheme),
            "URL muss mit http:// oder https:// beginnen."
        );
        assert_eq!(
            validation_message(RadioValidationError::DuplicateUrl),
            "URL ist bereits vorhanden."
        );
    }
}
