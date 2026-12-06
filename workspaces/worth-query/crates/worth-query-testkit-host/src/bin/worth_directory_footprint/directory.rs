use std::path::{Path, PathBuf};

pub(super) struct ProfileDirectory(PathBuf);

impl ProfileDirectory {
    pub(super) fn open_fresh() -> Self {
        let path =
            std::env::temp_dir().join(format!("worth-directory-footprint-{}", std::process::id()));
        std::fs::create_dir(&path).expect("create a fresh Directory Home for this process");
        Self(path)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ProfileDirectory {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove the profiling directory: {error}");
        }
    }
}
