//! Playlists, stations and settings together with their files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use player_core::audio::Decoder;
use player_core::equalizer::Equalizer;
use player_core::metadata::load_track;
use player_core::playlist::{Playlist, PlaylistStore};
use player_core::radio::{validate_station, RadioStation, RadioStore};
use player_core::settings::{Settings, SettingsStore, VISUALIZER_BAR_CHOICES};
use uuid::Uuid;

use crate::types::*;

/// The user's data. Every change is written to disk before it counts; if
/// writing fails, everything stays as it was.
///
/// Calls read or write files. That is quick, except for
/// [`Library::add_tracks`], which belongs on a background thread.
#[derive(uniffi::Object)]
pub struct Library {
    /// The app's documents folder. Tracks below it are stored relative to
    /// it, because iOS may move the folder.
    documents: PathBuf,
    playlists: Mutex<Vec<Playlist>>,
    playlist_store: PlaylistStore,
    stations: Mutex<Vec<RadioStation>>,
    radio_store: RadioStore,
    settings: Mutex<Settings>,
    settings_store: SettingsStore,
    unreadable: Vec<StoreKind>,
}

#[uniffi::export]
impl Library {
    /// Loads the files in `data_dir`; `documents_dir` is the folder the
    /// music is copied to. Files that cannot be read are kept as
    /// `*.corrupt`, see [`Library::unreadable_files`].
    #[uniffi::constructor]
    pub fn open(data_dir: String, documents_dir: String) -> Result<Arc<Library>, AppError> {
        std::fs::create_dir_all(&documents_dir)?;
        let documents = std::fs::canonicalize(&documents_dir)?;
        let data = PathBuf::from(data_dir);
        let playlist_store =
            PlaylistStore::with_media_root(data.join("playlists.json"), &documents);
        let radio_store = RadioStore::new(data.join("radios.json"));
        let settings_store = SettingsStore::new(data.join("settings.json"));

        let mut unreadable = Vec::new();
        let playlists = playlist_store.load().unwrap_or_else(|_| {
            unreadable.push(StoreKind::Playlists);
            Vec::new()
        });
        let stations = radio_store.load().unwrap_or_else(|_| {
            unreadable.push(StoreKind::Stations);
            Vec::new()
        });
        let settings = settings_store.load().unwrap_or_else(|_| {
            unreadable.push(StoreKind::Settings);
            Settings::default()
        });
        Ok(Arc::new(Library {
            documents,
            playlists: Mutex::new(playlists),
            playlist_store,
            stations: Mutex::new(stations),
            radio_store,
            settings: Mutex::new(settings),
            settings_store,
            unreadable,
        }))
    }

    /// Files that could not be read at start and therefore begin empty.
    pub fn unreadable_files(&self) -> Vec<StoreKind> {
        self.unreadable.clone()
    }

    pub fn playlists(&self) -> Vec<PlaylistInfo> {
        lock(&self.playlists).iter().map(playlist_info).collect()
    }

    pub fn tracks(&self, playlist_id: String) -> Result<Vec<TrackInfo>, AppError> {
        let playlist = self.playlist(&playlist_id).ok_or(AppError::NotFound)?;
        Ok(playlist.tracks.iter().map(TrackInfo::probe).collect())
    }

    pub fn create_playlist(&self, name: String) -> Result<PlaylistInfo, AppError> {
        let playlist = Playlist::new(valid_name(&name)?);
        let info = playlist_info(&playlist);
        self.change_playlists(|playlists| {
            playlists.push(playlist);
            Ok(())
        })?;
        Ok(info)
    }

    pub fn rename_playlist(&self, playlist_id: String, name: String) -> Result<(), AppError> {
        let name = valid_name(&name)?;
        self.change_playlist(&playlist_id, |playlist| {
            playlist.name = name;
            Ok(())
        })
    }

    /// Deletes a playlist but no music. Returns the files in the documents
    /// folder that no playlist uses any more, so the app can ask whether
    /// to delete them.
    pub fn delete_playlist(&self, playlist_id: String) -> Result<Vec<String>, AppError> {
        self.change_playlists(|playlists| {
            let index = position(playlists, &playlist_id)?;
            let removed = playlists.remove(index);
            Ok(self.orphans(
                playlists,
                removed.tracks.into_iter().map(|track| track.path),
            ))
        })
    }

    /// Adds MP3 files to the end of a playlist, reading their tags.
    /// Unplayable files are skipped. Slow for many files: call it on a
    /// background thread and in batches to show progress.
    pub fn add_tracks(
        &self,
        playlist_id: String,
        paths: Vec<String>,
    ) -> Result<AddResult, AppError> {
        self.add(&playlist_id, paths, &HashSet::new())
    }

    /// Like [`Library::add_tracks`], but leaves out files the playlist
    /// already contains, so that an import can be repeated or continued.
    /// Those count neither as added nor as skipped.
    pub fn add_new_tracks(
        &self,
        playlist_id: String,
        paths: Vec<String>,
    ) -> Result<AddResult, AppError> {
        let playlist = self.playlist(&playlist_id).ok_or(AppError::NotFound)?;
        let present = playlist.tracks.into_iter().map(|track| track.path);
        self.add(&playlist_id, paths, &present.collect())
    }

    /// Removes tracks from a playlist but no music. Returns unused files
    /// like [`Library::delete_playlist`].
    pub fn remove_tracks(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> Result<Vec<String>, AppError> {
        let ids: HashSet<Uuid> = track_ids
            .iter()
            .filter_map(|id| Uuid::parse_str(id).ok())
            .collect();
        self.change_playlists(|playlists| {
            let index = position(playlists, &playlist_id)?;
            let (removed, kept) = std::mem::take(&mut playlists[index].tracks)
                .into_iter()
                .partition::<Vec<_>, _>(|track| ids.contains(&track.id));
            playlists[index].tracks = kept;
            Ok(self.orphans(playlists, removed.into_iter().map(|track| track.path)))
        })
    }

    /// Moves the track at index `from` so that it ends up at index `to`.
    pub fn move_track(&self, playlist_id: String, from: u32, to: u32) -> Result<(), AppError> {
        self.change_playlist(&playlist_id, |playlist| {
            if playlist.move_entry(from as usize, to as usize) {
                Ok(())
            } else {
                Err(AppError::NotFound)
            }
        })
    }

    pub fn stations(&self) -> Vec<StationInfo> {
        lock(&self.stations).iter().map(StationInfo::from).collect()
    }

    /// Adds a station; an empty genre means none.
    pub fn add_station(
        &self,
        name: String,
        url: String,
        genre: String,
    ) -> Result<StationInfo, AppError> {
        self.change_stations(|stations| {
            let (name, url, genre) = validate_station(&name, &url, &genre, stations, None)?;
            let station = RadioStation::new(name, url, genre);
            let info = StationInfo::from(&station);
            stations.push(station);
            Ok(info)
        })
    }

    pub fn update_station(
        &self,
        station_id: String,
        name: String,
        url: String,
        genre: String,
    ) -> Result<(), AppError> {
        let id = parse_id(&station_id)?;
        self.change_stations(|stations| {
            let (name, url, genre) = validate_station(&name, &url, &genre, stations, Some(id))?;
            let station = stations
                .iter_mut()
                .find(|station| station.id == id)
                .ok_or(AppError::NotFound)?;
            station.name = name;
            station.url = url;
            station.genre = genre;
            Ok(())
        })
    }

    pub fn delete_station(&self, station_id: String) -> Result<(), AppError> {
        let id = parse_id(&station_id)?;
        self.change_stations(|stations| {
            let index = stations
                .iter()
                .position(|station| station.id == id)
                .ok_or(AppError::NotFound)?;
            stations.remove(index);
            Ok(())
        })
    }

    /// The last saved equalizer curve (ten gains in dB), or the default
    /// preset if none was saved yet.
    pub fn eq_gains(&self) -> Vec<f32> {
        let saved = lock(&self.settings).eq_gains;
        saved.map_or_else(|| self.default_gains(), |gains| gains.to_vec())
    }

    /// Stores the curve for the next start. Meant for the end of a slider
    /// drag; [`crate::PlayerController::set_eq`] makes it audible.
    pub fn save_eq_gains(&self, gains: Vec<f32>) -> Result<(), AppError> {
        let gains = valid_gains(gains)?;
        self.change_settings(|settings| {
            settings.eq_gains = Some(gains);
            Ok(())
        })
    }

    /// The curve of the default preset, or a flat one: what "reset" means.
    pub fn default_gains(&self) -> Vec<f32> {
        let mut eq = Equalizer::default();
        lock(&self.settings).preset_store.reset(&mut eq);
        eq.gains_db.to_vec()
    }

    /// Built-in presets first, then the user's own.
    pub fn presets(&self) -> Vec<PresetInfo> {
        let settings = lock(&self.settings);
        let store = &settings.preset_store;
        store
            .all()
            .into_iter()
            .map(|preset| PresetInfo {
                builtin: !store.is_user_preset(&preset.name),
                is_default: store.default_name.as_ref() == Some(&preset.name),
                gains: preset.gains_db.to_vec(),
                name: preset.name,
            })
            .collect()
    }

    /// Saves a preset, replacing an own one of the same name.
    pub fn save_preset(&self, name: String, gains: Vec<f32>) -> Result<(), AppError> {
        let gains = valid_gains(gains)?;
        self.change_settings(|settings| {
            settings.preset_store.save(&name, gains)?;
            Ok(())
        })
    }

    pub fn rename_preset(&self, name: String, new_name: String) -> Result<(), AppError> {
        self.change_settings(|settings| {
            settings.preset_store.rename(&name, &new_name)?;
            Ok(())
        })
    }

    pub fn delete_preset(&self, name: String) -> Result<(), AppError> {
        self.change_settings(|settings| {
            if settings.preset_store.delete(&name) {
                Ok(())
            } else {
                Err(AppError::NotFound)
            }
        })
    }

    /// Chooses the preset for [`Library::default_gains`]; `None` is flat.
    pub fn set_default_preset(&self, name: Option<String>) -> Result<(), AppError> {
        self.change_settings(|settings| {
            if let Some(name) = &name {
                settings.preset_store.find(name).ok_or(AppError::NotFound)?;
            }
            settings.preset_store.default_name = name;
            Ok(())
        })
    }

    pub fn visualizer(&self) -> VisualizerSettings {
        let settings = lock(&self.settings);
        VisualizerSettings {
            bars: settings.visualizer_bars as u32,
            gradient: settings.visualizer_gradient,
        }
    }

    pub fn set_visualizer(&self, visualizer: VisualizerSettings) -> Result<(), AppError> {
        let bars = visualizer.bars as usize;
        if !VISUALIZER_BAR_CHOICES.contains(&bars) {
            return Err(AppError::InvalidValue);
        }
        self.change_settings(|settings| {
            settings.visualizer_bars = bars;
            settings.visualizer_gradient = visualizer.gradient;
            Ok(())
        })
    }
}

impl Library {
    fn add(
        &self,
        playlist_id: &str,
        paths: Vec<String>,
        present: &HashSet<PathBuf>,
    ) -> Result<AddResult, AppError> {
        let mut tracks = Vec::new();
        let mut skipped = Vec::new();
        for path in paths {
            // iOS reports its folders both as /var/… and /private/var/….
            match std::fs::canonicalize(&path) {
                Ok(real) if present.contains(&real) => {}
                Ok(real) if Decoder::open(&real).is_ok() => tracks.push(load_track(&real)),
                _ => skipped.push(path),
            }
        }
        let added = tracks.len() as u32;
        if added > 0 {
            self.change_playlist(playlist_id, |playlist| {
                playlist.tracks.extend(tracks);
                Ok(())
            })?;
        } else {
            self.playlist(playlist_id).ok_or(AppError::NotFound)?;
        }
        Ok(AddResult { added, skipped })
    }

    pub(crate) fn playlist(&self, id: &str) -> Option<Playlist> {
        let playlists = lock(&self.playlists);
        let index = position(&playlists, id).ok()?;
        Some(playlists[index].clone())
    }

    /// All stations and the index of the one called `id`.
    pub(crate) fn station_with_list(&self, id: &str) -> Option<(usize, Vec<RadioStation>)> {
        let id = Uuid::parse_str(id).ok()?;
        let stations = lock(&self.stations).clone();
        let index = stations.iter().position(|station| station.id == id)?;
        Some((index, stations))
    }

    fn change_playlist(
        &self,
        id: &str,
        change: impl FnOnce(&mut Playlist) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        self.change_playlists(|playlists| {
            let index = position(playlists, id)?;
            change(&mut playlists[index])
        })
    }

    fn change_playlists<T>(
        &self,
        change: impl FnOnce(&mut Vec<Playlist>) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        commit(&self.playlists, change, |all| self.playlist_store.save(all))
    }

    fn change_stations<T>(
        &self,
        change: impl FnOnce(&mut Vec<RadioStation>) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        commit(&self.stations, change, |all| self.radio_store.save(all))
    }

    fn change_settings(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        commit(&self.settings, change, |all| self.settings_store.save(all))
    }

    /// Those of `candidates` that lie in the documents folder and are in
    /// none of `playlists`.
    fn orphans(
        &self,
        playlists: &[Playlist],
        candidates: impl Iterator<Item = PathBuf>,
    ) -> Vec<String> {
        let used: HashSet<&Path> = playlists
            .iter()
            .flat_map(|playlist| &playlist.tracks)
            .map(|track| track.path.as_path())
            .collect();
        let mut seen = HashSet::new();
        candidates
            .filter(|path| path.starts_with(&self.documents) && path.exists())
            .filter(|path| !used.contains(path.as_path()) && seen.insert(path.clone()))
            .filter_map(|path| path.to_str().map(str::to_owned))
            .collect()
    }
}

/// Applies `change` to a copy, saves that and only then keeps it.
fn commit<S: Clone, T>(
    current: &Mutex<S>,
    change: impl FnOnce(&mut S) -> Result<T, AppError>,
    save: impl FnOnce(&S) -> std::io::Result<()>,
) -> Result<T, AppError> {
    let mut current = lock(current);
    let mut changed = current.clone();
    let result = change(&mut changed)?;
    save(&changed)?;
    *current = changed;
    Ok(result)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // `commit` assigns only complete values, so a poisoned one is valid.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn playlist_info(playlist: &Playlist) -> PlaylistInfo {
    PlaylistInfo {
        id: playlist.id.to_string(),
        name: playlist.name.clone(),
        track_count: playlist.tracks.len() as u32,
    }
}

fn parse_id(id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(id).map_err(|_| AppError::NotFound)
}

fn position(playlists: &[Playlist], id: &str) -> Result<usize, AppError> {
    let id = parse_id(id)?;
    playlists
        .iter()
        .position(|playlist| playlist.id == id)
        .ok_or(AppError::NotFound)
}

fn valid_name(name: &str) -> Result<String, AppError> {
    match name.trim() {
        "" => Err(AppError::EmptyName),
        name => Ok(name.to_owned()),
    }
}

/// Exactly ten finite gains. The equalizer itself limits their range.
fn valid_gains(gains: Vec<f32>) -> Result<[f32; 10], AppError> {
    let gains: [f32; 10] = gains.try_into().map_err(|_| AppError::InvalidValue)?;
    if gains.iter().all(|gain| gain.is_finite()) {
        Ok(gains)
    } else {
        Err(AppError::InvalidValue)
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
