use super::{
    ArtifactTreeDirectory, ArtifactTreeFailure, ArtifactTreeFailureKind, ArtifactTreeMedia,
};

impl ArtifactTreeMedia<'_> {
    /// Returns confined file names from one artifact directory.
    ///
    /// The caller supplies the retained-entry bound. Directories, non-Unicode
    /// names, and breadth beyond that bound are damaged evidence, not omissions.
    pub fn list_file_names_bounded(
        &self,
        directory: &ArtifactTreeDirectory,
        limit: usize,
    ) -> Result<Box<[String]>, ArtifactTreeFailure> {
        let mut names = Vec::new();
        self.visit_file_names_bounded(directory, limit, |name| names.push(name))?;
        names.sort_unstable();
        Ok(names.into_boxed_slice())
    }

    /// Inspect only confined, portable file names without staging a directory's
    /// entire inventory. The breadth bound counts every entry.
    pub fn visit_file_names_bounded(
        &self,
        directory: &ArtifactTreeDirectory,
        limit: usize,
        mut visit: impl FnMut(String),
    ) -> Result<(), ArtifactTreeFailure> {
        let owner = self.operation_owner()?;
        let directory = self.open_directory(&owner, directory)?;
        let entries = directory.entries().map_err(|error| {
            ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, &error)
        })?;
        for (index, entry) in entries.enumerate() {
            if index == limit {
                return Err(ArtifactTreeFailure::structural(
                    ArtifactTreeFailureKind::AccessLimitExceeded,
                ));
            }
            let entry = entry.map_err(|error| {
                ArtifactTreeFailure::io(ArtifactTreeFailureKind::Damaged, &error)
            })?;
            let kind = entry.file_type().map_err(|error| {
                ArtifactTreeFailure::io(ArtifactTreeFailureKind::Damaged, &error)
            })?;
            if !kind.is_file() {
                return Err(ArtifactTreeFailure::structural(
                    ArtifactTreeFailureKind::Damaged,
                ));
            }
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| ArtifactTreeFailure::structural(ArtifactTreeFailureKind::Damaged))?;
            super::path::validate_component(&name)
                .map_err(|_| ArtifactTreeFailure::structural(ArtifactTreeFailureKind::Damaged))?;
            visit(name);
        }
        Ok(())
    }
}

pub(super) fn listing_failure(error: &std::io::Error) -> ArtifactTreeFailure {
    ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, error)
}

pub(super) fn classify_entry(
    entry: <super::listing_provider::DirectoryEntries as Iterator>::Item,
) -> Result<super::ArtifactTreeDirectoryEntry, ArtifactTreeFailure> {
    use worth_store_physical_format::store_namespace::NamespaceEntryType;

    let entry = entry.map_err(|error| listing_failure(&error))?;
    let kind = entry.file_type().map_err(|error| listing_failure(&error))?;
    let entry_type = if kind.is_file() {
        NamespaceEntryType::RegularFile
    } else if kind.is_dir() {
        NamespaceEntryType::Directory
    } else if kind.is_symlink() {
        NamespaceEntryType::LinkLike
    } else {
        NamespaceEntryType::Other
    };
    Ok(super::ArtifactTreeDirectoryEntry::new(
        entry.file_name(),
        entry_type,
    ))
}
