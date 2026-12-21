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
//! files are only probed for visible rows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use core::metadata::load_track;
use core::player::PlayerState;
use core::playlist::Playlist;
use eframe::egui;

use crate::app::App;
use crate::{heading, transport};

/// Row height (sans inter-row spacing) used by `show_rows`; every row
/// is forced to exactly this height so the virtualization math holds.
const ROW_HEIGHT: f32 = 24.0;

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

fn column_widths(available: f32) -> ColumnWidths {
    let fixed = GRIP_WIDTH + ARTIST_WIDTH + ALBUM_WIDTH + DURATION_WIDTH + REMOVE_WIDTH;
    ColumnWidths {
        grip: GRIP_WIDTH,
        title: (available - fixed).max(80.0),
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

fn header_cell(ui: &mut egui::Ui, width: f32, text: &str) {
    ui.allocate_ui(egui::vec2(width, ROW_HEIGHT), |ui| {
        ui.set_width(width);
        ui.label(egui::RichText::new(text).strong());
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
                app.selected_row = None;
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
        let can_remove = app.selected_row.is_some_and(|row| {
            app.playlists
                .get(app.selected)
                .is_some_and(|playlist| row < playlist.tracks.len())
        });
        if ui
            .add_enabled(can_remove, egui::Button::new("Eintrag entfernen"))
            .clicked()
        {
            if let Some(row) = app.selected_row {
                remove_entry(app, row);
            }
        }
    });
}

fn remove_entry(app: &mut App, index: usize) {
    if let Some(playlist) = app.playlists.get_mut(app.selected) {
        if playlist.remove(index).is_some() {
            app.selected_row = None;
            if app.persist_playlists() {
                app.playlist_status = Some("Eintrag entfernt.".to_owned());
            }
        }
    }
}

/// Creates a first playlist when none exists, so adding files never
/// has nowhere to go. The caller persists after adding.
fn ensure_selected_playlist(app: &mut App) -> usize {
    if app.playlists.is_empty() {
        let name = unique_playlist_name(&app.playlists, "Neue Playlist");
        app.playlists.push(Playlist::new(name));
        app.selected = 0;
        app.selected_row = None;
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
    app.selected_row = Some(track_index);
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
                            app.selected_row = None;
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
                        app.selected_row = None;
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

    heading::show(ui, "Playlist");

    show_toolbar(ui, app);

    if let Some(status) = &app.playlist_status {
        ui.colored_label(egui::Color32::from_rgb(255, 180, 120), status.as_str());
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
                ui.label("Keine Playlists. Lege eine neue Playlist an.");
            });
        show_dialogs(ui, app);
        return;
    }
    let selected_index = app.selected;
    if app
        .selected_row
        .is_some_and(|row| row >= app.playlists[selected_index].tracks.len())
    {
        app.selected_row = None;
    }

    let widths = column_widths(ui.available_width());
    show_header(ui, widths);

    let total = app.playlists[selected_index].tracks.len();
    if total == 0 {
        // Same fill-the-space requirement as the empty-playlists case
        // above, so the panel does not collapse to its minimum.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label("Keine Titel. Dateien hinzufügen oder hierher ziehen.");
            });
    } else {
        let current_id = state.current_track.as_ref().map(|track| track.id);
        let selected_row = app.selected_row;
        let playlist = &app.playlists[selected_index];
        let mut pending_move: Option<(usize, usize)> = None;
        let mut pending_select: Option<usize> = None;
        let mut pending_play: Option<usize> = None;
        let mut pending_remove: Option<usize> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, total, |ui, range| {
                for index in range {
                    let track = &playlist.tracks[index];
                    let missing = !track.path.exists();
                    let is_current = current_id == Some(track.id);
                    let is_selected = selected_row == Some(index);
                    let mut frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 0));
                    if is_current {
                        frame = frame.fill(egui::Color32::from_rgb(62, 82, 118));
                    } else if is_selected {
                        frame = frame.fill(egui::Color32::from_rgb(52, 52, 60));
                    }

                    let (row_inner, dropped) = ui.dnd_drop_zone(frame, |ui| {
                        ui.set_height(ROW_HEIGHT);
                        ui.horizontal(|ui| {
                            fixed_cell(ui, widths.grip, |ui| {
                                ui.dnd_drag_source(
                                    egui::Id::unique(("playlist_drag", index)),
                                    index,
                                    |ui| {
                                        ui.label("⋮⋮").on_hover_text("Ziehen zum Umordnen");
                                    },
                                );
                            });

                            let title_text = if missing {
                                format!("{} (Datei fehlt)", track.title)
                            } else {
                                track.title.clone()
                            };
                            let title_response = fixed_cell(ui, widths.title, |ui| {
                                let mut rich = egui::RichText::new(title_text);
                                if missing {
                                    rich = rich.color(egui::Color32::from_rgb(230, 140, 120));
                                }
                                ui.add(egui::Label::new(rich).truncate())
                            });

                            fixed_cell(ui, widths.artist, |ui| {
                                ui.add(egui::Label::new(or_dash(&track.artist)).truncate())
                            });
                            fixed_cell(ui, widths.album, |ui| {
                                ui.add(egui::Label::new(or_dash(&track.album)).truncate())
                            });
                            fixed_cell(ui, widths.duration, |ui| ui.label(format_duration(track)));

                            let remove_response = fixed_cell(ui, widths.remove, |ui| {
                                ui.add(egui::Button::new("✕").small())
                            });

                            (
                                title_response.clicked(),
                                title_response.double_clicked(),
                                remove_response.clicked(),
                            )
                        })
                    });

                    // `horizontal` returns an `InnerResponse` wrapping
                    // the row's action tuple, nested inside the drop
                    // zone's `InnerResponse`.
                    let (clicked, double_clicked, remove) = row_inner.inner.inner;
                    if double_clicked {
                        pending_play = Some(index);
                    } else if clicked {
                        pending_select = Some(index);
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
                        if app.selected_row == Some(from) {
                            app.selected_row = Some(to);
                        }
                        if app.persist_playlists() {
                            app.playlist_status = Some("Eintrag verschoben.".to_owned());
                        }
                    }
                }
            }
            if let Some(index) = pending_select {
                app.selected_row = Some(index);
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
}
