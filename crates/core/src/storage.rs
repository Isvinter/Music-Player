//! Helpers shared by the JSON stores.

use std::path::{Path, PathBuf};

/// Moves a file that could not be loaded out of the way, to
/// `<file>.corrupt` (or `.corrupt.2`, …), so the next save does not
/// overwrite data that may still be recoverable. Returns the new path, or
/// `None` when nothing was moved.
pub fn set_aside(path: &Path) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    let base = format!("{}.corrupt", path.display());
    let backup = std::iter::once(base.clone())
        .chain((2..).map(|number| format!("{base}.{number}")))
        .map(PathBuf::from)
        .find(|candidate| !candidate.exists())?;
    std::fs::rename(path, &backup).ok()?;
    Some(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_aside_ohne_datei_verschiebt_nichts() {
        let path = std::env::temp_dir().join("mp3_player_storage_test_missing.json");
        assert_eq!(set_aside(&path), None);
    }
}
