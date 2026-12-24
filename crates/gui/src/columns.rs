//! Resizable table columns shared by the playlist and the radio list.

use eframe::egui;

use crate::theme;

/// Narrowest width a column can be dragged to.
pub const MIN_COLUMN_WIDTH: f32 = 48.0;
/// Width the stretching first column keeps when the window gets narrow.
const MIN_FIRST_WIDTH: f32 = 80.0;
/// Widest stored width accepted from the settings file.
const MAX_COLUMN_WIDTH: f32 = 4_000.0;

/// Distance from a boundary at which it can be grabbed.
const GRAB_DISTANCE: f32 = 6.0;

/// Widths of all columns for `available` width: the first column takes
/// what the `stored` ones leave. In a narrow window the stored columns
/// shrink proportionally, so the row never overflows its panel.
pub fn fit_columns(stored: &[f32], available: f32) -> Vec<f32> {
    let wanted: f32 = stored.iter().sum();
    let room = (available - MIN_FIRST_WIDTH).max(0.0);
    let scale = if wanted > room { room / wanted } else { 1.0 };
    let first = (available - wanted * scale).max(MIN_FIRST_WIDTH);
    std::iter::once(first)
        .chain(stored.iter().map(|width| width * scale))
        .collect()
}

/// Moves the boundary right of column `boundary` by `delta`. The two
/// neighbours exchange the width and stop at [`MIN_COLUMN_WIDTH`]; all
/// other columns stay where they are.
pub fn move_boundary(widths: &mut [f32], boundary: usize, delta: f32) {
    let lowest = (MIN_COLUMN_WIDTH - widths[boundary]).min(0.0);
    let highest = (widths[boundary + 1] - MIN_COLUMN_WIDTH).max(0.0);
    let delta = delta.clamp(lowest, highest);
    widths[boundary] += delta;
    widths[boundary + 1] -= delta;
}

/// Replaces stored widths that make no sense by their default.
pub fn sanitize(stored: &mut [f32], defaults: &[f32]) {
    for (width, default) in stored.iter_mut().zip(defaults) {
        // Shrunk columns of a narrow window may be below the drag minimum.
        if !(1.0..=MAX_COLUMN_WIDTH).contains(width) {
            *width = *default;
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HeaderResponse {
    /// A column boundary moved in this frame.
    pub changed: bool,
    /// A drag ended; time to persist the widths.
    pub released: bool,
}

/// Renders the header row and lets the user drag the boundaries between
/// the columns in `widths`. `leading` and `trailing` are the fixed columns
/// for the grip handle and the remove button.
pub fn show_header(
    ui: &mut egui::Ui,
    id: &str,
    leading: Option<f32>,
    labels: &[&str],
    trailing: f32,
    widths: &mut [f32],
) -> HeaderResponse {
    let spacing = ui.spacing().item_spacing.x;
    let mut cells = Vec::with_capacity(labels.len());
    ui.horizontal(|ui| {
        if let Some(leading) = leading {
            header_cell(ui, leading, "");
        }
        for (label, width) in labels.iter().zip(widths.iter()) {
            cells.push(header_cell(ui, *width, label));
        }
        header_cell(ui, trailing, "");
    });

    let mut result = HeaderResponse::default();
    for (boundary, cell) in cells[..cells.len() - 1].iter().enumerate() {
        let x = cell.right() + spacing / 2.0;
        let grab_area =
            egui::Rect::from_x_y_ranges(x - GRAB_DISTANCE..=x + GRAB_DISTANCE, cell.y_range());
        let response = ui
            .interact(
                grab_area,
                egui::Id::unique(("column_boundary", id, boundary)),
                egui::Sense::drag(),
            )
            .on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
        let color = if response.hovered() || response.dragged() {
            theme::ACCENT
        } else {
            theme::BORDER_STRONG
        };
        ui.painter()
            .vline(x, cell.y_range().shrink(6.0), egui::Stroke::new(1.0, color));
        // Follow the pointer position, not its movement: after hitting the
        // minimum width the boundary would otherwise lag behind.
        if let Some(pointer) = response.interact_pointer_pos() {
            if response.dragged() && response.drag_delta().x != 0.0 {
                move_boundary(widths, boundary, pointer.x - x);
                result.changed = true;
            }
        }
        result.released |= response.drag_stopped();
    }
    if result.changed {
        // The header above was laid out with the old widths.
        ui.ctx().request_repaint();
    }
    result
}

fn header_cell(ui: &mut egui::Ui, width: f32, text: &str) -> egui::Rect {
    ui.allocate_ui(egui::vec2(width, theme::ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.set_height(theme::ROW_HEIGHT);
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .strong()
                    .color(theme::TEXT_SECONDARY),
            )
            .selectable(false)
            .truncate(),
        );
    })
    .response
    .rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erste_spalte_bekommt_den_rest() {
        assert_eq!(
            fit_columns(&[190.0, 100.0, 60.0], 800.0),
            [450.0, 190.0, 100.0, 60.0]
        );
    }

    #[test]
    fn schmales_fenster_staucht_statt_zu_ueberlaufen() {
        let widths = fit_columns(&[400.0, 200.0], 380.0);
        assert_eq!(widths, [80.0, 200.0, 100.0]);
    }

    #[test]
    fn grenze_verschiebt_breite_zwischen_nachbarn() {
        let mut widths = [300.0, 200.0, 100.0];
        move_boundary(&mut widths, 1, 30.0);
        assert_eq!(widths, [300.0, 230.0, 70.0]);
        move_boundary(&mut widths, 0, -50.0);
        assert_eq!(widths, [250.0, 280.0, 70.0]);
    }

    #[test]
    fn grenze_haelt_die_mindestbreite_ein() {
        let mut widths = [300.0, 200.0, 100.0];
        move_boundary(&mut widths, 1, 500.0);
        assert_eq!(widths[2], MIN_COLUMN_WIDTH);
        move_boundary(&mut widths, 1, -900.0);
        assert_eq!(widths[1], MIN_COLUMN_WIDTH);
        assert_eq!(widths.iter().sum::<f32>(), 600.0);
    }

    #[test]
    fn unbrauchbare_breiten_werden_ersetzt() {
        let mut stored = [f32::NAN, -5.0, 120.0];
        sanitize(&mut stored, &[190.0, 191.0, 64.0]);
        assert_eq!(stored, [190.0, 191.0, 120.0]);
    }

    #[test]
    fn ziehen_an_der_kopfzeile_aendert_die_breite() {
        let ctx = egui::Context::default();
        let mut widths = [300.0, 200.0, 100.0];
        let mut responses = Vec::new();
        let button = |x: f32, pressed: bool| egui::Event::PointerButton {
            pos: egui::pos2(x, 14.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = |x: f32| egui::Event::PointerMoved(egui::pos2(x, 14.0));
        // No leading column and no spacing: boundary 0 starts at x = 300.
        for events in [
            vec![moved(300.0)],
            vec![button(300.0, true)],
            vec![moved(340.0)],
            vec![button(340.0, false)],
        ] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 200.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                responses.push(show_header(
                    ui,
                    "test",
                    None,
                    &["A", "B", "C"],
                    36.0,
                    &mut widths,
                ));
            });
            output.textures_delta.clear();
        }
        assert_eq!(widths, [340.0, 160.0, 100.0]);
        assert!(responses.iter().any(|response| response.changed));
        assert!(responses.last().unwrap().released);
    }
}
