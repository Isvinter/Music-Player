use serde::{Deserialize, Serialize};

use crate::equalizer::Equalizer;

/// A named 10-band EQ setting, in decibels per band (see
/// [`Equalizer::FREQUENCIES`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqPreset {
    pub name: String,
    pub gains_db: [f32; 10],
}

/// The built-in presets, in display order: Flat, Bass+, Treble+, Pop, Rock.
///
/// All gains are within −12…+12 dB. These are plain data; applying one
/// goes through [`Equalizer::set_gain`] so gains are clamped and the
/// filters rebuilt.
pub fn builtin_presets() -> Vec<EqPreset> {
    vec![
        EqPreset {
            name: "Flat".to_owned(),
            gains_db: [0.0; 10],
        },
        EqPreset {
            name: "Bass+".to_owned(),
            gains_db: [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        },
        EqPreset {
            name: "Treble+".to_owned(),
            gains_db: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 7.0, 9.0],
        },
        EqPreset {
            name: "Pop".to_owned(),
            gains_db: [2.0, 2.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0, 1.0],
        },
        EqPreset {
            name: "Rock".to_owned(),
            gains_db: [5.0, 4.0, 2.0, 0.0, -1.0, -1.0, 1.0, 3.0, 5.0, 6.0],
        },
    ]
}

/// Holds user-defined EQ presets plus the name of the preset to restore
/// when the EQ is reset.
///
/// Built-in presets (see [`builtin_presets`]) are not stored here; they
/// are data compiled into the binary. Persistence of this store is owned
/// by the settings file (Task 13), which embeds it in the settings JSON;
/// this type is only serializable and keeps in-memory behaviour.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetStore {
    pub user_presets: Vec<EqPreset>,
    pub default_name: Option<String>,
}

impl PresetStore {
    pub fn new() -> PresetStore {
        PresetStore::default()
    }

    /// Applies the preset named by `default_name` to `eq`, searching
    /// user presets first and then the built-in presets.
    ///
    /// Returns `true` when a preset was found and applied, `false` when
    /// there is no default or the name matches no preset — in which case
    /// `eq` is left untouched.
    pub fn apply_default(&self, eq: &mut Equalizer) -> bool {
        let Some(name) = &self.default_name else {
            return false;
        };
        let Some(preset) = self.find(name) else {
            return false;
        };
        for (band, gain) in preset.gains_db.iter().enumerate() {
            eq.set_gain(band, *gain);
        }
        true
    }

    /// Restores `eq` to the default preset, or to flat (all 0 dB) when
    /// there is no default or the default names an unknown preset.
    pub fn reset(&self, eq: &mut Equalizer) {
        if !self.apply_default(eq) {
            eq.flat();
        }
    }

    /// Looks a preset up by name; a user preset shadows a built-in of the
    /// same name.
    pub fn find(&self, name: &str) -> Option<EqPreset> {
        if let Some(preset) = self.user_presets.iter().find(|preset| preset.name == name) {
            return Some(preset.clone());
        }
        builtin_presets()
            .into_iter()
            .find(|preset| preset.name == name)
    }
}

impl PresetStore {
    /// All presets in display order: built-in first, then user presets.
    pub fn all(&self) -> Vec<EqPreset> {
        let mut presets = builtin_presets();
        presets.extend(self.user_presets.iter().cloned());
        presets
    }

    /// Whether `name` denotes a user preset (as opposed to a built-in).
    pub fn is_user_preset(&self, name: &str) -> bool {
        self.user_presets.iter().any(|preset| preset.name == name)
    }

    /// Saves `gains_db` under `name` (trimmed) and returns the name used.
    /// An existing user preset is replaced; built-in names are rejected.
    pub fn save(&mut self, name: &str, gains_db: [f32; 10]) -> Result<String, PresetError> {
        let name = valid_name(name)?;
        match self
            .user_presets
            .iter_mut()
            .find(|preset| preset.name == name)
        {
            Some(existing) => existing.gains_db = gains_db,
            None => self.user_presets.push(EqPreset {
                name: name.clone(),
                gains_db,
            }),
        }
        Ok(name)
    }

    /// Renames the user preset `old_name` to `new_name` (trimmed), keeping
    /// its gains and its role as the default.
    pub fn rename(&mut self, old_name: &str, new_name: &str) -> Result<String, PresetError> {
        let new_name = valid_name(new_name)?;
        if new_name != old_name && self.is_user_preset(&new_name) {
            return Err(PresetError::DuplicateName);
        }
        let preset = self
            .user_presets
            .iter_mut()
            .find(|preset| preset.name == old_name)
            .ok_or(PresetError::NotFound)?;
        preset.name = new_name.clone();
        if self.default_name.as_deref() == Some(old_name) {
            self.default_name = Some(new_name.clone());
        }
        Ok(new_name)
    }

    /// Deletes the user preset `name`; `false` when there is none. If it
    /// was the default, a reset falls back to flat.
    pub fn delete(&mut self, name: &str) -> bool {
        let before = self.user_presets.len();
        self.user_presets.retain(|preset| preset.name != name);
        let deleted = self.user_presets.len() < before;
        if deleted && self.default_name.as_deref() == Some(name) {
            self.default_name = None;
        }
        deleted
    }
}

/// Why a preset could not be saved or renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetError {
    EmptyName,
    BuiltinName,
    DuplicateName,
    NotFound,
}

fn valid_name(name: &str) -> Result<String, PresetError> {
    let name = name.trim();
    if name.is_empty() {
        Err(PresetError::EmptyName)
    } else if builtin_presets().iter().any(|preset| preset.name == name) {
        Err(PresetError::BuiltinName)
    } else {
        Ok(name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_enthalten_genau_die_fuenf_namen_in_reichweite() {
        let presets = builtin_presets();

        let names: Vec<&str> = presets.iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(names, ["Flat", "Bass+", "Treble+", "Pop", "Rock"]);
        for preset in &presets {
            assert_eq!(preset.gains_db.len(), 10);
            for gain in preset.gains_db {
                assert!(
                    (-12.0..=12.0).contains(&gain),
                    "gain {gain} of preset {} outside -12..=+12 dB",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn flat_preset_hat_alle_gains_bei_null() {
        let flat = builtin_presets()
            .into_iter()
            .find(|preset| preset.name == "Flat")
            .expect("Flat preset should exist");
        assert_eq!(flat.gains_db, [0.0; 10]);
    }

    #[test]
    fn reset_mit_standard_bass_plus_stellt_bass_plus_gains_her() {
        let store = PresetStore {
            default_name: Some("Bass+".to_owned()),
            ..Default::default()
        };
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(9, -12.0);

        store.reset(&mut eq);

        let bass_plus = builtin_presets()
            .into_iter()
            .find(|preset| preset.name == "Bass+")
            .expect("Bass+ preset should exist");
        assert_eq!(eq.gains_db, bass_plus.gains_db);
    }

    #[test]
    fn reset_ohne_standard_stellt_flat_her() {
        let store = PresetStore::default();
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(0, 12.0);
        eq.set_gain(9, -12.0);

        store.reset(&mut eq);

        assert_eq!(eq.gains_db, [0.0; 10]);
    }

    #[test]
    fn reset_mit_unbekanntem_standard_stellt_flat_her() {
        let store = PresetStore {
            default_name: Some("GibtEsNicht".to_owned()),
            ..Default::default()
        };
        let mut eq = Equalizer::new(48_000);
        eq.set_gain(0, 12.0);

        store.reset(&mut eq);

        assert_eq!(eq.gains_db, [0.0; 10]);
    }

    #[test]
    fn reset_mit_eigenem_standard_stellt_eigene_gains_her() {
        let mut store = PresetStore::default();
        store.user_presets.push(EqPreset {
            name: "Mein".to_owned(),
            gains_db: [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        });
        store.default_name = Some("Mein".to_owned());
        let mut eq = Equalizer::new(48_000);

        store.reset(&mut eq);

        assert_eq!(
            eq.gains_db,
            [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn preset_json_roundtrip_erhaelt_preset_identisch() {
        let preset = EqPreset {
            name: "Mein".to_owned(),
            gains_db: [1.0, -2.0, 3.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0],
        };

        let json = serde_json::to_string(&preset).expect("preset should serialize");
        let decoded: EqPreset =
            serde_json::from_str(&json).expect("preset JSON should deserialize");

        assert_eq!(decoded, preset);
    }

    #[test]
    fn preset_store_json_roundtrip_erhaelt_store_identisch() {
        let mut store = PresetStore::default();
        store.user_presets.push(EqPreset {
            name: "Mein".to_owned(),
            gains_db: [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        });
        store.default_name = Some("Mein".to_owned());

        let json = serde_json::to_string(&store).expect("store should serialize");
        let decoded: PresetStore =
            serde_json::from_str(&json).expect("store JSON should deserialize");

        assert_eq!(decoded, store);
    }
}
