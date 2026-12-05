//! Fresh Directory Home paths shared by concurrent courts.
use std::path::{Path, PathBuf};

pub struct TestDirectory(PathBuf);

impl TestDirectory {
    pub fn new(case: &str) -> Self {
        let path = std::env::temp_dir().join(format!("worth-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).expect("create a fresh Directory Home path");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
