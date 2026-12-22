//! Playlist panel (bottom panel): playlist selection, track list,
//! file/folder dialogs, drag & drop and reordering.
//!
//! Adding always goes into the selected playlist; metadata is loaded
//! with [`core::metadata::load_track`] at add time (never at startup)
//! and every change is persisted with [`PlaylistStore::save`] (atomic).
//! Dropped files and folders come from egui's `InputState::raw`
//! (`dropped_files`); folders are searched recursively for `.mp3`
//! files (case-insensitive). Reordering uses egui's drag-and-drop:
//! each row has a grip handle as drag source and the whole row as a
//! drop zone, so dropping a row onto another moves it there.
//! Double-clicking a row starts playback of the playlist starting at
//! that track (via [`core::player::Player::play_from`], so the stored
//! order is untouched and the clicked track plays first, with or
//! without shuffle).
//! The list is virtualized with [`egui::ScrollArea::show_rows`] so
//! thousands of tracks only render the visible ones, and missing
//! files are only probed for visible rows. Rows are multi-selectable
//! (plain / Ctrl / Shift click and arrow keys, see [`RowSelection`]);
//! „Eintrag entfernen" removes all selected rows.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use core::metadata::load_track;
use core::player::PlayerState;
use core::playlist::Playlist;
use eframe::egui;

use crate::app::App;
use crate::{theme, transport};

/// Row height (sans inter-row spacing) used by `show_rows`; every row
/// is forced to exactly this height so the virtualization math holds.
const ROW_HEIGHT: f32 = crate::theme::ROW_HEIGHT;

/// Multi-selection state for the track list of the selected playlist.
///
/// Runtime-only state (never persisted). `anchor` is the last row
/// marked by a plain or Ctrl+click and is the start of a Shift+click
/// range; `cursor` is the last row clicked or moved to with the arrow
/// keys. Shift+click and Shift+arrows are additive: they only ever
/// add rows, never remove others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowSelection {
    indices: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
}

impl RowSelection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.indices.contains(&index)
    }

    /// Selected indices in ascending order.
    pub fn selected(&self) -> Vec<usize> {
        self.indices.iter().copied().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn clear(&mut self) {
        self.indices.clear();
        self.anchor = None;
        self.cursor = None;
    }

    pub fn select_single(&mut self, index: usize) {
        self.indices.clear();
        self.indices.insert(index);
        self.anchor = Some(index);
        self.cursor = Some(index);
    }

    /// Applies a click on `index`. Ctrl takes precedence over Shift:
    /// Ctrl toggles the row and moves anchor/cursor; Shift adds the
    /// whole range from the anchor (no-op range-wise without an
    /// anchor, then it behaves like a plain click); a plain click
    /// selects only this row.
    pub fn click(&mut self, index: usize, shift: bool, ctrl: bool) {
        if ctrl {
            if !self.indices.insert(index) {
                self.indices.remove(&index);
            }
            self.anchor = Some(index);
            self.cursor = Some(index);
        } else if shift {
            if let Some(anchor) = self.anchor {
                for row in anchor.min(index)..=anchor.max(index) {
                    self.indices.insert(row);
                }
                self.cursor = Some(index);
            } else {
                self.select_single(index);
            }
        } else {
            self.select_single(index);
        }
    }

    /// Moves the cursor by `delta` (clamped to the list) and returns
    /// the new cursor, or `None` for an empty list. Without a cursor,
    /// a negative delta starts at the last row, any other at the
    /// first. With `extend`, the new row is added to the selection;
    /// without it, only the new row stays selected.
    pub fn move_cursor(&mut self, delta: i32, total: usize, extend: bool) -> Option<usize> {
        if total == 0 {
            return None;
        }
        let next = match self.cursor {
            Some(cursor) => (cursor as i32 + delta).clamp(0, total as i32 - 1) as usize,
            None => {
                if delta < 0 {
                    total - 1
                } else {
                    0
                }
            }
        };
        if extend {
            self.indices.insert(next);
            self.cursor = Some(next);
        } else if self.cursor != Some(next) {
            // Plain arrow: replace the selection with the new row —
            // but at a list boundary the cursor does not move, and
            // the current (possibly multi-) selection must survive.
            self.select_single(next);
        }
        Some(next)
    }

    /// Drops indices and pointers at or beyond `total`.
    pub fn retain_valid(&mut self, total: usize) {
        self.indices.retain(|&index| index < total);
        if self.anchor.is_some_and(|anchor| anchor >= total) {
            self.anchor = None;
        }
        if self.cursor.is_some_and(|cursor| cursor >= total) {
            self.cursor = None;
        }
    }

    /// Remaps the selection after the row at `index` was removed:
    /// the removed row drops out, higher indices shift down by one.
    pub fn remove_index(&mut self, index: usize) {
        self.indices = self
            .indices
            .iter()
            .filter_map(|&row| {
                if row < index {
                    Some(row)
                } else if row > index {
                    Some(row - 1)
                } else {
                    None
                }
            })
            .collect();
        let remap = |pointer: Option<usize>| match pointer {
            Some(row) if row < index => Some(row),
            Some(row) if row > index => Some(row - 1),
            _ => None,
        };
        self.anchor = remap(self.anchor);
        self.cursor = remap(self.cursor);
    }

    /// Remaps the selection after the row at `from` was moved to `to`
    /// (same semantics as [`Playlist::move_entry`]).
    pub fn move_entry(&mut self, from: usize, to: usize) {
        let remap = |row: usize| {
            if row == from {
                to
            } else if from < to && from < row && row <= to {
                row - 1
            } else if to < from && to <= row && row < from {
                row + 1
            } else {
                row
            }
        };
        self.indices = self.indices.iter().map(|&row| remap(row)).collect();
        self.anchor = self.anchor.map(remap);
        self.cursor = self.cursor.map(remap);
    }
}

/// Rect of row `target` when the row starting at `range_start` is at
/// `range_top` and rows are `step` apart. Linear extrapolation, so
/// it also works for rows above/below the rendered range — needed
/// because `show_rows` only renders the viewport plus one extra row
/// below, never rows above it.
fn row_rect_for_target(
    range_start: usize,
    range_top: f32,
    target: usize,
    step: f32,
    width: f32,
) -> egui::Rect {
    let offset = target as i32 - range_start as i32;
    egui::Rect::from_min_size(
        egui::pos2(0.0, range_top + offset as f32 * step),
        egui::vec2(width, ROW_HEIGHT),
    )
}

const GRIP_WIDTH: f32 = 28.0;
const ARTIST_WIDTH: f32 = 190.0;
const ALBUM_WIDTH: f32 = 190.0;
const DURATION_WIDTH: f32 = 64.0;
const REMOVE_WIDTH: f32 = 36.0;

/// Fixed column widths; only the title column stretches.
#[derive(Debug, Clone, Copy)]
struct ColumnWidths {
    grip: f32,
    title: f32,
    artist: f32,
    album: f32,
    duration: f32,
    remove: f32,
}

fn column_widths(available: f32, spacing_x: f32) -> ColumnWidths {
    let fixed = GRIP_WIDTH + ARTIST_WIDTH + ALBUM_WIDTH + DURATION_WIDTH + REMOVE_WIDTH;
    // Reserve the five inter-cell gaps and the row Frame's 4+4 px
    // inner margins, so the ✕ column is not clipped by the
    // `ScrollArea` viewport.
    ColumnWidths {
        grip: GRIP_WIDTH,
        title: (available - fixed - 5.0 * spacing_x - 8.0).max(80.0),
        artist: ARTIST_WIDTH,
        album: ALBUM_WIDTH,
        duration: DURATION_WIDTH,
        remove: REMOVE_WIDTH,
    }
}

/// Whether `path` has a `.mp3` extension (case-insensitive).
pub fn is_mp3_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
}

/// Expands `paths` to a sorted, deduplicated list of `.mp3` files:
/// files are kept when they are MP3s, directories are searched
/// recursively (only `.mp3`, case-insensitive). Unreadable directories
/// and missing paths are skipped instead of failing.
pub fn collect_mp3_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut result = Vec::new();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    for path in paths {
        collect_from(path, &mut result, &mut visited_dirs);
    }
    result.sort();
    result.dedup();
    result
}

fn collect_from(path: &Path, out: &mut Vec<PathBuf>, visited_dirs: &mut HashSet<PathBuf>) {
    if path.is_dir() {
        // Canonicalize so the same directory reached through different
        // paths (or a symlink cycle) is only walked once.
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !visited_dirs.insert(canonical) {
            return;
        }
        let mut entries: Vec<PathBuf> = match std::fs::read_dir(path) {
            Ok(read_dir) => read_dir
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .collect(),
            Err(_) => return,
        };
        entries.sort();
        for entry in entries {
            collect_from(&entry, out, visited_dirs);
        }
    } else if path.is_file() && is_mp3_path(path) {
        out.push(path.to_path_buf());
    }
}

/// Adds every MP3 file in `mp3_paths` to `playlist`, loading metadata
/// (with filename fallback) per file at add time. Returns the number
/// of tracks added; non-MP3 paths are ignored.
pub fn add_mp3_paths(playlist: &mut Playlist, mp3_paths: &[PathBuf]) -> usize {
    let mut added = 0;
    for path in mp3_paths {
        if is_mp3_path(path) {
            playlist.add(load_track(path));
            added += 1;
        }
    }
    added
}

/// A playlist name based on `base` that does not clash with an
/// existing playlist name: `base`, then `base 2`, `base 3`, ...
pub fn unique_playlist_name(playlists: &[Playlist], base: &str) -> String {
    if !playlists.iter().any(|playlist| playlist.name == base) {
        return base.to_owned();
    }
    for number in 2.. {
        let candidate = format!("{base} {number}");
        if !playlists.iter().any(|playlist| playlist.name == candidate) {
            return candidate;
        }
    }
    unreachable!("the loop always finds a free name")
}

/// Formats a track's cached duration as `m:ss`, or `--:--` when
/// unknown.
pub fn format_duration(track: &core::track::Track) -> String {
    track.duration_secs.map_or_else(
        || "--:--".to_owned(),
        |duration| transport::format_time(duration as f64),
    )
}

fn or_dash(value: &Option<String>) -> String {
    value
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("—")
        .to_owned()
}

/// Renders a text cell of exactly `width` and [`ROW_HEIGHT`].
fn fixed_cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui(egui::vec2(width, ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.set_height(ROW_HEIGHT);
        add(ui)
    })
    .inner
}

/// Renders a truncated text cell of exactly `width` and [`ROW_HEIGHT`]
/// and returns a response covering the *whole cell*, not just the
/// glyphs. A plain `Label` is only clickable over its galley rect, so
/// clicking the empty part of a column (or any column other than the
/// title) used to do nothing; the explicit `Sense::click` interact on
/// the cell rect makes the entire row selectable / double-clickable.
/// The label itself is display-only (`hover`, not selectable) so it
/// does not compete with the cell for clicks.
fn text_cell(ui: &mut egui::Ui, width: f32, rich: egui::RichText) -> egui::Response {
    ui.allocate_ui(egui::vec2(width, ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.set_height(ROW_HEIGHT);
        let response = ui.interact(
            ui.max_rect(),
            // `unique_id`, not `scope_id`: sibling cells share a
            // scope, so a scope-based id would collide across cells.
            ui.unique_id().with("text_cell"),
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

fn show_header(ui: &mut egui::Ui, widths: ColumnWidths) {
    ui.horizontal(|ui| {
        header_cell(ui, widths.grip, "");
        header_cell(ui, widths.title, "Titel");
        header_cell(ui, widths.artist, "Künstler");
        header_cell(ui, widths.album, "Album");
        header_cell(ui, widths.duration, "Dauer");
        header_cell(ui, widths.remove, "");
    });
}

fn show_toolbar(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.label("Playlist:");
        if app.playlists.is_empty() {
            ui.label("—");
        } else {
            let previous_selected = app.selected.min(app.playlists.len() - 1);
            let names: Vec<String> = app
                .playlists
                .iter()
                .map(|playlist| playlist.name.clone())
                .collect();
            egui::ComboBox::from_label("Ausgewählte Playlist")
                .selected_text(names[previous_selected].clone())
                .width(200.0)
                .show_ui(ui, |ui| {
                    for (index, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut app.selected, index, name.clone());
                    }
                });
            if app.selected != previous_selected {
                app.selection.clear();
            }
        }

        if ui.button("Neue Playlist").clicked() {
            app.new_playlist_name = unique_playlist_name(&app.playlists, "Neue Playlist");
            app.show_new_playlist = true;
        }
        if ui
            .add_enabled(!app.playlists.is_empty(), egui::Button::new("Umbenennen"))
            .clicked()
        {
            if let Some(playlist) = app.playlists.get(app.selected) {
                app.rename_playlist_name = playlist.name.clone();
                app.show_rename_playlist = true;
            }
        }
        if ui
            .add_enabled(!app.playlists.is_empty(), egui::Button::new("Löschen"))
            .clicked()
        {
            app.show_delete_playlist = true;
        }
    });

    ui.horizontal(|ui| {
        if ui.button("Datei(en) hinzufügen").clicked() {
            let files = rfd::FileDialog::new()
                .set_title("MP3-Dateien hinzufügen")
                .add_filter("MP3", &["mp3"])
                .pick_files();
            if let Some(files) = files {
                handle_add_paths(app, &files);
            }
        }
        if ui.button("Ordner hinzufügen").clicked() {
            let folder = rfd::FileDialog::new()
                .set_title("Ordner mit MP3-Dateien")
                .pick_folder();
            if let Some(folder) = folder {
                handle_add_paths(app, &[folder]);
            }
        }
        let can_remove = !app.selection.is_empty()
            && app.playlists.get(app.selected).is_some_and(|playlist| {
                app.selection
                    .selected()
                    .iter()
                    .all(|&row| row < playlist.tracks.len())
            });
        if ui
            .add_enabled(can_remove, egui::Button::new("Eintrag entfernen"))
            .clicked()
        {
            remove_selected(app);
        }
    });
}

/// Removes the single row at `index` (the row's ✕ button) and drops
/// it from the selection, shifting higher selected indices down.
fn remove_entry(app: &mut App, index: usize) {
    if let Some(playlist) = app.playlists.get_mut(app.selected) {
        if playlist.remove(index).is_some() {
            app.selection.remove_index(index);
            if app.persist_playlists() {
                app.playlist_status = Some("Eintrag entfernt.".to_owned());
            }
        }
    }
}

/// Removes every selected row (highest index first, so lower indices
/// stay valid) and clears the selection.
fn remove_selected(app: &mut App) {
    let mut indices = app.selection.selected();
    if indices.is_empty() {
        return;
    }
    indices.sort_unstable_by(|a, b| b.cmp(a));
    let mut removed = 0;
    if let Some(playlist) = app.playlists.get_mut(app.selected) {
        for index in indices {
            if playlist.remove(index).is_some() {
                removed += 1;
            }
        }
    }
    app.selection.clear();
    if removed > 0 && app.persist_playlists() {
        app.playlist_status = Some(if removed == 1 {
            "1 Eintrag entfernt.".to_owned()
        } else {
            format!("{removed} Einträge entfernt.")
        });
    }
}

/// Creates a first playlist when none exists, so adding files never
/// has nowhere to go. The caller persists after adding.
fn ensure_selected_playlist(app: &mut App) -> usize {
    if app.playlists.is_empty() {
        let name = unique_playlist_name(&app.playlists, "Neue Playlist");
        app.playlists.push(Playlist::new(name));
        app.selected = 0;
        app.selection.clear();
    }
    app.selected.min(app.playlists.len() - 1)
}

/// Adds all MP3s found in `paths` (files and/or folders) to the
/// selected playlist, loading metadata at add time and persisting
/// afterwards. Reports the outcome in `app.playlist_status`.
pub fn handle_add_paths(app: &mut App, paths: &[PathBuf]) {
    let mp3_paths = collect_mp3_paths(paths);
    if mp3_paths.is_empty() {
        app.playlist_status = Some("Keine MP3-Dateien gefunden.".to_owned());
        return;
    }
    let selected = ensure_selected_playlist(app);
    let added = add_mp3_paths(&mut app.playlists[selected], &mp3_paths);
    if app.persist_playlists() {
        app.playlist_status = Some(if added == 1 {
            "1 Titel hinzugefügt.".to_owned()
        } else {
            format!("{added} Titel hinzugefügt.")
        });
    }
}

/// Starts playback of the playlist at `playlist_index`, beginning at
/// `track_index`. [`Player::play_from`] keeps the stored playlist
/// order unchanged, plays the clicked track first (rotated queue order
/// without shuffle, shuffled remainder with shuffle) and skips
/// missing files.
fn play_from_index(app: &mut App, playlist_index: usize, track_index: usize) {
    let Some(playlist) = app.playlists.get(playlist_index).cloned() else {
        return;
    };
    if track_index >= playlist.tracks.len() {
        return;
    }
    app.selection.select_single(track_index);
    app.player.play_from(&playlist, track_index);
}

fn show_dialogs(ui: &mut egui::Ui, app: &mut App) {
    // `Window::open` holds a mutable borrow of its flag while `show`
    // runs, so button handlers request closing via a separate flag
    // and the App flag is updated after the window returns.
    if app.show_new_playlist {
        let mut open = true;
        let mut request_close = false;
        egui::Window::new("Neue Playlist")
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label("Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut app.new_playlist_name)
                        .hint_text("Neue Playlist"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Abbrechen").clicked() {
                        request_close = true;
                    }
                    if ui.button("Anlegen").clicked() {
                        let name = app.new_playlist_name.trim().to_owned();
                        if name.is_empty() {
                            app.playlist_status =
                                Some("Playlist-Name darf nicht leer sein.".to_owned());
                        } else {
                            app.playlists.push(Playlist::new(name.clone()));
                            app.selected = app.playlists.len() - 1;
                            app.selection.clear();
                            if app.persist_playlists() {
                                app.playlist_status = Some(format!("Playlist „{name}“ angelegt."));
                            }
                            request_close = true;
                        }
                    }
                });
            });
        app.show_new_playlist = open && !request_close;
    }

    if app.show_rename_playlist && !app.playlists.is_empty() {
        let mut open = true;
        let mut request_close = false;
        egui::Window::new("Playlist umbenennen")
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label("Neuer Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut app.rename_playlist_name).hint_text("Playlist"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Abbrechen").clicked() {
                        request_close = true;
                    }
                    if ui.button("Speichern").clicked() {
                        let name = app.rename_playlist_name.trim().to_owned();
                        if name.is_empty() {
                            app.playlist_status =
                                Some("Playlist-Name darf nicht leer sein.".to_owned());
                        } else if let Some(playlist) = app.playlists.get_mut(app.selected) {
                            playlist.name = name.clone();
                            if app.persist_playlists() {
                                app.playlist_status =
                                    Some(format!("Playlist in „{name}“ umbenannt."));
                            }
                            request_close = true;
                        }
                    }
                });
            });
        app.show_rename_playlist = open && !request_close;
    }

    if app.show_delete_playlist && !app.playlists.is_empty() {
        let selected = app.selected.min(app.playlists.len() - 1);
        let name = app.playlists[selected].name.clone();
        let track_count = app.playlists[selected].tracks.len();
        let mut open = true;
        let mut request_close = false;
        egui::Window::new("Playlist löschen?")
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "„{name}“ mit {track_count} Titel(n) wirklich löschen?"
                ));
                ui.horizontal(|ui| {
                    if ui.button("Abbrechen").clicked() {
                        request_close = true;
                    }
                    if ui.button("Löschen").clicked() {
                        app.playlists.remove(selected);
                        app.selected = app.playlists.len().saturating_sub(1);
                        app.selection.clear();
                        if app.persist_playlists() {
                            app.playlist_status = Some(format!("Playlist „{name}“ gelöscht."));
                        }
                        request_close = true;
                    }
                });
            });
        app.show_delete_playlist = open && !request_close;
    }
}

/// Renders the playlist panel into `ui`: toolbar, optional status,
/// column header and the virtualized track list.
pub fn show(ui: &mut egui::Ui, app: &mut App, state: &PlayerState) {
    // Drop events arrive only in this frame's input; collect the
    // paths once and handle them before rendering the list.
    let (dropped, hovered) = ui.input(|input| {
        (
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>(),
            !input.raw.hovered_files.is_empty(),
        )
    });
    if !dropped.is_empty() {
        handle_add_paths(app, &dropped);
    }

    if app.selected >= app.playlists.len() {
        app.selected = app.playlists.len().saturating_sub(1);
    }

    // No panel heading here: the bottom-panel tabs already name
    // this view (and carry the heading font size).
    show_toolbar(ui, app);

    if let Some(status) = &app.playlist_status {
        ui.colored_label(crate::theme::STATUS, status.as_str());
    }
    if hovered {
        ui.label("Dateien loslassen, um sie zur ausgewählten Playlist hinzuzufügen.");
    }

    if app.playlists.is_empty() {
        // Fill the remaining height: without a space-taking widget the
        // panel's Frame rect shrinks to the content height, and egui
        // stores that as the panel's persisted size, collapsing it to
        // its minimum on the next frame.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.colored_label(
                    theme::TEXT_MUTED,
                    "Keine Playlists. Lege eine neue Playlist an.",
                );
            });
        show_dialogs(ui, app);
        return;
    }
    let selected_index = app.selected;
    app.selection
        .retain_valid(app.playlists[selected_index].tracks.len());

    let widths = column_widths(ui.available_width(), ui.spacing().item_spacing.x);
    show_header(ui, widths);

    let total = app.playlists[selected_index].tracks.len();
    if total == 0 {
        // Same fill-the-space requirement as the empty-playlists case
        // above, so the panel does not collapse to its minimum.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.colored_label(
                    theme::TEXT_MUTED,
                    "Keine Titel. Dateien hinzufügen oder hierher ziehen.",
                );
            });
    } else {
        let current_id = state.current_track.as_ref().map(|track| track.id);
        let selection = app.selection.clone();
        // Arrow keys move the selection, unless a widget (e.g. a name
        // field in a dialog) currently has focus or a dialog is open
        // at all — a dialog's field only gains focus on click, so
        // the focus check alone would steal arrows from an open
        // dialog. Shift is checked first: `consume_key` matches
        // logically and would otherwise let a Shift+arrow also fire
        // the plain-arrow check.
        let mut scroll_to_row: Option<usize> = None;
        if !app.show_new_playlist
            && !app.show_rename_playlist
            && !app.show_delete_playlist
            && ui.ctx().memory(|memory| memory.focused().is_none())
        {
            let (shift_down, shift_up, down, up) = ui.ctx().input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowDown),
                    input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowUp),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                )
            });
            let (delta, extend) = if shift_down {
                (1, true)
            } else if shift_up {
                (-1, true)
            } else if down {
                (1, false)
            } else if up {
                (-1, false)
            } else {
                (0, false)
            };
            if delta != 0 {
                let before = app.selection.clone();
                if let Some(next) = app.selection.move_cursor(delta, total, extend) {
                    if before != app.selection {
                        ui.ctx().request_repaint();
                    }
                    if before.cursor != Some(next) {
                        scroll_to_row = Some(next);
                    }
                }
            }
        }
        let playlist = &app.playlists[selected_index];
        let mut pending_move: Option<(usize, usize)> = None;
        // Carries the modifiers held on release, so Shift/Ctrl+click
        // can be applied once the row loop has finished.
        let mut pending_select: Option<(usize, egui::Modifiers)> = None;
        let mut pending_play: Option<usize> = None;
        let mut pending_remove: Option<usize> = None;
        // Modifiers held during this frame (a click registers on
        // release, when the keys are still held).
        let click_modifiers = ui.input(|input| input.modifiers);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, total, |ui, range| {
                if let Some(target) = scroll_to_row {
                    // Scroll to the arrow-key target even when it is
                    // outside the rendered range (above the viewport
                    // `show_rows` renders nothing), by extrapolating
                    // its rect from the first rendered row.
                    let step = ROW_HEIGHT + ui.spacing().item_spacing.y;
                    let rect = row_rect_for_target(
                        range.start,
                        ui.max_rect().top(),
                        target,
                        step,
                        ui.max_rect().width(),
                    );
                    ui.scroll_to_rect(rect, None);
                }
                for index in range {
                    let track = &playlist.tracks[index];
                    let missing = !track.path.exists();
                    let is_current = current_id == Some(track.id);
                    let is_selected = selection.is_selected(index);
                    let mut frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 0));
                    if is_current {
                        frame = frame.fill(theme::ROW_CURRENT);
                    } else if is_selected {
                        frame = frame.fill(theme::ROW_SELECTED);
                    }

                    let (row_inner, dropped) = ui.dnd_drop_zone(frame, |ui| {
                        ui.set_height(ROW_HEIGHT);
                        ui.horizontal(|ui| {
                            fixed_cell(ui, widths.grip, |ui| {
                                ui.dnd_drag_source(
                                    egui::Id::unique(("playlist_drag", index)),
                                    index,
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new("⋮⋮").color(theme::TEXT_MUTED),
                                        )
                                        .on_hover_text("Ziehen zum Umordnen");
                                    },
                                );
                            });

                            let title_text = if missing {
                                format!("{} (Datei fehlt)", track.title)
                            } else {
                                track.title.clone()
                            };
                            let mut title_rich = egui::RichText::new(title_text);
                            if missing {
                                title_rich = title_rich.color(theme::DANGER);
                            } else if is_current {
                                title_rich = title_rich.color(theme::TEXT_PRIMARY);
                            }
                            let title_response = text_cell(ui, widths.title, title_rich);
                            let artist_response = text_cell(
                                ui,
                                widths.artist,
                                egui::RichText::new(or_dash(&track.artist)),
                            );
                            let album_response = text_cell(
                                ui,
                                widths.album,
                                egui::RichText::new(or_dash(&track.album)),
                            );
                            let duration_response = text_cell(
                                ui,
                                widths.duration,
                                egui::RichText::new(format_duration(track)),
                            );

                            let remove_response = fixed_cell(ui, widths.remove, |ui| {
                                ui.add(
                                    egui::Button::new(
                                        egui::RichText::new("✕").color(theme::TEXT_PRIMARY),
                                    )
                                    .fill(theme::SURFACE)
                                    .stroke(egui::Stroke::new(1.0, theme::BORDER_STRONG))
                                    .min_size(egui::vec2(28.0, 24.0))
                                    .corner_radius(theme::RADIUS_SM),
                                )
                            });

                            // Any text column selects / starts playback;
                            // only the grip (drag) and the ✕ button are
                            // excluded.
                            let clicked = title_response.clicked()
                                || artist_response.clicked()
                                || album_response.clicked()
                                || duration_response.clicked();
                            let double_clicked = title_response.double_clicked()
                                || artist_response.double_clicked()
                                || album_response.double_clicked()
                                || duration_response.double_clicked();
                            (clicked, double_clicked, remove_response.clicked())
                        })
                    });

                    // `horizontal` returns an `InnerResponse` wrapping
                    // the row's action tuple, nested inside the drop
                    // zone's `InnerResponse`.
                    let (clicked, double_clicked, remove) = row_inner.inner.inner;
                    if double_clicked {
                        pending_play = Some(index);
                    } else if clicked {
                        pending_select = Some((index, click_modifiers));
                    }
                    if remove {
                        pending_remove = Some(index);
                    }
                    if let Some(from) = dropped {
                        if *from != index {
                            pending_move = Some((*from, index));
                        }
                    }
                    ui.add_space(ui.spacing().item_spacing.y);
                }
            });

        if let Some(index) = pending_remove {
            remove_entry(app, index);
        } else if let Some(index) = pending_play {
            play_from_index(app, selected_index, index);
        } else {
            if let Some((from, to)) = pending_move {
                if let Some(playlist) = app.playlists.get_mut(app.selected) {
                    if playlist.move_entry(from, to) {
                        app.selection.move_entry(from, to);
                        if app.persist_playlists() {
                            app.playlist_status = Some("Eintrag verschoben.".to_owned());
                        }
                    }
                }
            }
            if let Some((index, modifiers)) = pending_select {
                let before = app.selection.clone();
                app.selection.click(index, modifiers.shift, modifiers.ctrl);
                if app.selection != before {
                    // The toolbar (with "Eintrag entfernen") is rendered
                    // before the list, so without a repaint it would
                    // still show the pre-click enabled state.
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    show_dialogs(ui, app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Temporary directory that is removed when dropped.
    struct TempDir {
        path: PathBuf,
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_dir() -> TempDir {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "mp3_player_playlist_panel_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir { path }
    }

    fn write_file(path: &Path, contents: &[u8]) -> PathBuf {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent should be creatable");
        }
        std::fs::write(path, contents).expect("fixture should be writable");
        path.to_path_buf()
    }

    #[test]
    fn zeilenhoehe_kommt_aus_dem_theme() {
        assert_eq!(ROW_HEIGHT, crate::theme::ROW_HEIGHT);
        assert_eq!(ROW_HEIGHT, 28.0);
    }

    #[test]
    fn is_mp3_path_ist_case_insensitiv() {
        assert!(is_mp3_path(Path::new("Song.mp3")));
        assert!(is_mp3_path(Path::new("Song.MP3")));
        assert!(is_mp3_path(Path::new("Song.Mp3")));
        assert!(!is_mp3_path(Path::new("Song.flac")));
        assert!(!is_mp3_path(Path::new("Song")));
        assert!(!is_mp3_path(Path::new("Song.mp3.bak")));
    }

    #[test]
    fn collect_mp3_paths_sucht_ordner_rekursiv_und_sortiert() {
        let dir = temp_dir();
        write_file(&dir.path.join("b.MP3"), b"not mp3");
        write_file(&dir.path.join("a.mp3"), b"not mp3");
        write_file(&dir.path.join("cover.jpg"), b"not mp3");
        write_file(&dir.path.join("sub/nested.mp3"), b"not mp3");
        write_file(&dir.path.join("sub/deeper/Deep.MP3"), b"not mp3");
        write_file(&dir.path.join("sub/notes.txt"), b"not mp3");

        let collected = collect_mp3_paths(std::slice::from_ref(&dir.path));

        assert_eq!(
            collected,
            vec![
                dir.path.join("a.mp3"),
                dir.path.join("b.MP3"),
                dir.path.join("sub/deeper/Deep.MP3"),
                dir.path.join("sub/nested.mp3"),
            ]
        );
    }

    #[test]
    fn collect_mp3_paths_filtert_dateien_und_entfernt_duplikate() {
        let dir = temp_dir();
        let song = write_file(&dir.path.join("Song.mp3"), b"not mp3");
        let other = write_file(&dir.path.join("Other.flac"), b"not mp3");

        let collected = collect_mp3_paths(&[song.clone(), dir.path.clone(), other]);

        assert_eq!(collected, vec![song]);
    }

    #[test]
    fn collect_mp3_paths_ueberspringt_fehlende_pfade() {
        let missing = PathBuf::from("/music_player_test/nicht-vorhanden.mp3");
        assert!(collect_mp3_paths(&[missing]).is_empty());
    }

    #[test]
    fn add_mp3_paths_laedt_metadaten_mit_fallback() {
        let dir = temp_dir();
        let song = write_file(&dir.path.join("Pink Floyd - Another Brick.mp3"), b"not mp3");
        let flac = write_file(&dir.path.join("Skipped.flac"), b"not mp3");
        let mut playlist = Playlist::new("Test");

        let added = add_mp3_paths(&mut playlist, &[song, flac]);

        assert_eq!(added, 1);
        assert_eq!(playlist.tracks.len(), 1);
        assert_eq!(playlist.tracks[0].title, "Another Brick");
        assert_eq!(playlist.tracks[0].artist.as_deref(), Some("Pink Floyd"));
    }

    #[test]
    fn unique_playlist_name_vermeidet_kollisionen() {
        let mut playlists = vec![Playlist::new("Neue Playlist")];
        assert_eq!(
            unique_playlist_name(&playlists, "Neue Playlist"),
            "Neue Playlist 2"
        );
        playlists.push(Playlist::new("Neue Playlist 2"));
        assert_eq!(
            unique_playlist_name(&playlists, "Neue Playlist"),
            "Neue Playlist 3"
        );
        assert_eq!(unique_playlist_name(&[], "Favoriten"), "Favoriten");
    }

    #[test]
    fn spaltenbreiten_lassen_abstand_und_frame_rand_fuer_die_loeschspalte() {
        let widths = column_widths(1000.0, 10.0);
        let total = widths.grip
            + widths.title
            + widths.artist
            + widths.album
            + widths.duration
            + widths.remove
            + 5.0 * 10.0
            + 8.0;
        assert!(
            (total - 1000.0).abs() < 0.01,
            "✕-Spalte muss ins Panel passen: {total}"
        );
    }

    #[test]
    fn format_duration_formatiert_oder_zeigt_striche() {
        let mut track = core::track::Track::from_path_fallback(Path::new("/music/Song.mp3"));
        assert_eq!(format_duration(&track), "--:--");
        track.duration_secs = Some(65);
        assert_eq!(format_duration(&track), "1:05");
    }

    #[test]
    fn or_dash_ersetzt_fehltende_werte() {
        assert_eq!(or_dash(&None), "—");
        assert_eq!(or_dash(&Some("  ".to_owned())), "—");
        assert_eq!(or_dash(&Some("Artist".to_owned())), "Artist");
    }

    /// Renders a `text_cell` once per pass and captures the cell
    /// response's rect / click state, so a synthetic pointer
    /// press/release can be fed in.
    fn render_title_cell(
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        captured: &std::cell::Cell<Option<(egui::Rect, bool)>>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            // Render four cells like a real row (title, artist, album,
            // duration) and capture the *second* one: a shared widget
            // id across cells would break its click handling.
            let _title = text_cell(ui, 300.0, egui::RichText::new("Song"));
            let response = text_cell(ui, 190.0, egui::RichText::new("Artist"));
            let _album = text_cell(ui, 190.0, egui::RichText::new("Album"));
            let _duration = text_cell(ui, 64.0, egui::RichText::new("3:33"));
            captured.set(Some((response.rect, response.clicked())));
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn klick_auf_leeren_bereich_einer_textzelle_waehlt_die_zeile() {
        let ctx = egui::Context::default();
        let captured = std::cell::Cell::new(None);
        render_title_cell(&ctx, 0.0, Vec::new(), &captured);
        let (rect, _) = captured
            .take()
            .expect("first pass should render the title cell");
        // Far right of the cell: inside the 190px cell, well past the
        // short "Artist" glyphs.
        let pos = egui::pos2(rect.max.x - 8.0, rect.center().y);
        assert!(rect.contains(pos), "click point should be inside the cell");
        render_title_cell(
            &ctx,
            0.016,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &captured,
        );
        render_title_cell(
            &ctx,
            0.032,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &captured,
        );
        let (_, clicked) = captured
            .take()
            .expect("release pass should render the title cell");
        assert!(
            clicked,
            "clicking the empty part of the title cell should count as a click on the row"
        );
    }

    #[test]
    fn click_normal_markiert_nur_diese_zeile() {
        let mut selection = RowSelection::new();
        selection.click(2, false, false);
        assert_eq!(selection.selected(), vec![2]);
        assert_eq!(selection.anchor, Some(2));
        assert_eq!(selection.cursor, Some(2));
    }

    #[test]
    fn click_ctrl_fuegt_hinzu_und_waehlt_ab() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(3, false, true);
        assert_eq!(selection.selected(), vec![1, 3]);
        selection.click(1, false, true);
        assert_eq!(selection.selected(), vec![3]);
        selection.click(3, false, true);
        assert!(selection.is_empty());
    }

    #[test]
    fn click_shift_markiert_bereich_additiv_und_bleibt_am_anker() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(5, true, false);
        assert_eq!(selection.selected(), vec![1, 2, 3, 4, 5]);
        assert_eq!(selection.anchor, Some(1));
        assert_eq!(selection.cursor, Some(5));
        // Range from the same anchor upwards adds, never removes.
        selection.click(0, true, false);
        assert_eq!(selection.selected(), vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn click_shift_nach_ctrl_berichtet_vom_neuen_anker() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(3, false, true);
        // Ctrl moved the anchor to 3, so Shift+click ranges from 3.
        selection.click(5, true, false);
        assert_eq!(selection.selected(), vec![1, 3, 4, 5]);
    }

    #[test]
    fn click_shift_und_ctrl_bevorzugt_ctrl() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(1, true, true);
        assert!(selection.is_empty());
    }

    #[test]
    fn click_shift_ohne_anker_verhaelt_sich_wie_normal() {
        let mut selection = RowSelection::new();
        selection.click(4, true, false);
        assert_eq!(selection.selected(), vec![4]);
        assert_eq!(selection.anchor, Some(4));
    }

    #[test]
    fn pfeiltaste_ohne_shift_markiert_einzelne_zeile() {
        let mut selection = RowSelection::new();
        assert_eq!(selection.move_cursor(1, 5, false), Some(0));
        assert_eq!(selection.selected(), vec![0]);
        assert_eq!(selection.move_cursor(1, 5, false), Some(1));
        assert_eq!(selection.selected(), vec![1]);
        assert_eq!(selection.move_cursor(-1, 5, false), Some(0));
        assert_eq!(selection.move_cursor(-1, 5, false), Some(0));
        assert_eq!(selection.selected(), vec![0]);

        let mut fresh = RowSelection::new();
        assert_eq!(fresh.move_cursor(-1, 5, false), Some(4));
        assert_eq!(fresh.selected(), vec![4]);
    }

    #[test]
    fn move_cursor_ohne_titel_gibt_nichts_zurueck() {
        let mut selection = RowSelection::new();
        assert_eq!(selection.move_cursor(1, 0, false), None);
        assert!(selection.is_empty());
    }

    #[test]
    fn shift_pfeiltaste_markiert_zusätzlich() {
        let mut selection = RowSelection::new();
        selection.click(2, false, false);
        assert_eq!(selection.move_cursor(1, 5, true), Some(3));
        assert_eq!(selection.selected(), vec![2, 3]);
        assert_eq!(selection.move_cursor(1, 5, true), Some(4));
        assert_eq!(selection.selected(), vec![2, 3, 4]);
        // Moving back adds nothing and removes nothing.
        assert_eq!(selection.move_cursor(-1, 5, true), Some(3));
        assert_eq!(selection.selected(), vec![2, 3, 4]);
        assert_eq!(selection.anchor, Some(2));
    }

    #[test]
    fn pfeiltaste_am_listenende_bewahrt_mehrfachauswahl() {
        let mut selection = RowSelection::new();
        selection.click(2, false, false);
        selection.click(4, false, true);
        // Cursor is already on the last row: plain ↓ must not
        // collapse the multi-selection to just the cursor row.
        assert_eq!(selection.move_cursor(1, 5, false), Some(4));
        assert_eq!(selection.selected(), vec![2, 4]);
    }

    #[test]
    fn zielzeile_oberhalb_des_sichtbaren_bereichs_wird_extrapoliert() {
        // Visible rows start at 10 (top y=240), row step 28: row 3
        // sits 7 steps above the first rendered row.
        let rect = row_rect_for_target(10, 240.0, 3, 28.0, 400.0);
        assert_eq!(rect.min.y, 240.0 - 7.0 * 28.0);
        assert_eq!(rect.max.y, rect.min.y + ROW_HEIGHT);
        assert_eq!(rect.width(), 400.0);
    }

    #[test]
    fn zielzeile_unterhalb_des_sichtbaren_bereichs_wird_extrapoliert() {
        let rect = row_rect_for_target(10, 240.0, 12, 28.0, 400.0);
        assert_eq!(rect.min.y, 240.0 + 2.0 * 28.0);
    }

    #[test]
    fn shift_pfeiltaste_am_listenende_bleibt_stehen() {
        let mut selection = RowSelection::new();
        selection.click(4, false, false);
        assert_eq!(selection.move_cursor(1, 5, true), Some(4));
        assert_eq!(selection.selected(), vec![4]);
    }

    #[test]
    fn move_entry_verschiebt_markierung() {
        let mut selection = RowSelection::new();
        selection.click(0, false, false);
        selection.click(2, false, true);
        // [A,B,C,D,E] -> remove A, insert at 2 -> [B,C,A,D,E]:
        // A 0->2, C 2->1. Anchor/cursor track the last (Ctrl) click, C.
        selection.move_entry(0, 2);
        assert_eq!(selection.selected(), vec![1, 2]);
        assert_eq!(selection.anchor, Some(1));
        assert_eq!(selection.cursor, Some(1));

        let mut other = RowSelection::new();
        other.click(0, false, false);
        other.click(2, false, true);
        other.click(4, false, true);
        // Remove E, insert at 1 -> [A,E,B,C,D]: A 0, C 2->3, E 4->1.
        other.move_entry(4, 1);
        assert_eq!(other.selected(), vec![0, 1, 3]);
    }

    #[test]
    fn remove_index_rueckt_hoehere_indizes_nach() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(3, false, true);
        // Anchor/cursor track the last (Ctrl) click at 3, which shifts
        // down when row 1 is removed.
        selection.remove_index(1);
        assert_eq!(selection.selected(), vec![2]);
        assert_eq!(selection.anchor, Some(2));
        assert_eq!(selection.cursor, Some(2));

        // Removing the pointed-at row clears the pointers.
        let mut only = RowSelection::new();
        only.click(1, false, false);
        only.remove_index(1);
        assert!(only.is_empty());
        assert_eq!(only.anchor, None);
        assert_eq!(only.cursor, None);
    }

    #[test]
    fn retain_valid_entfernt_ungueltige_indizes() {
        let mut selection = RowSelection::new();
        selection.click(1, false, false);
        selection.click(4, false, true);
        selection.retain_valid(3);
        assert_eq!(selection.selected(), vec![1]);
        // Anchor/cursor pointed at 4, now out of range.
        assert_eq!(selection.anchor, None);
        assert_eq!(selection.cursor, None);

        let mut valid = RowSelection::new();
        valid.click(1, false, false);
        valid.click(2, false, true);
        valid.retain_valid(3);
        assert_eq!(valid.selected(), vec![1, 2]);
        assert_eq!(valid.anchor, Some(2));
        assert_eq!(valid.cursor, Some(2));
    }
}
