use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A folder removed again at the end of the test.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        let path = std::env::temp_dir().join(format!(
            "mp3_player_ffi_test_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("temp dir");
        TempDir(path)
    }

    pub fn sub(&self, name: &str) -> String {
        text(&self.0.join(name))
    }

    /// Copies the silent MP3 fixture to `name` and returns its path.
    pub fn mp3(&self, name: &str) -> String {
        let target = self.0.join(name);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("folder");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/silence-10s.mp3");
        std::fs::copy(fixture, &target).expect("fixture");
        text(&target)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}
