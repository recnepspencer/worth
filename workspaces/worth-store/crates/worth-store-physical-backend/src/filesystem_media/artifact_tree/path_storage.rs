use super::ArtifactTreeMedia;

pub(super) fn qualified() -> bool {
    cfg!(any(windows, target_os = "macos", target_os = "linux"))
}

impl ArtifactTreeMedia<'_> {
    /// No allocation, opening, or ambient path authority is involved.
    /// Qualification depends only on the target operating system (Windows,
    /// macOS, or Linux), whose path-storage arithmetic this module models.
    pub fn path_storage_is_qualified(&self) -> bool {
        qualified()
    }
}
