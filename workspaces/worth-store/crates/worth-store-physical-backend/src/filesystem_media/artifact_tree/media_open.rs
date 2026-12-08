#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use cap_fs_ext::OpenOptionsFollowExt;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use cap_primitives::fs::FollowSymlinks;
use cap_std::fs::Dir;

use super::super::artifact_tree_effects::{begin, open_directory, open_optional_directory};
use super::path::ArtifactTreeRoot;
use super::{
    ArtifactTreeDirectory, ArtifactTreeFailure, ArtifactTreeFailureKind, ArtifactTreeMedia,
};
use crate::filesystem_media::{FilesystemMediaOwner, MediaOperationRole};

#[derive(Clone, Copy)]
pub(super) enum FileAccess {
    ReadOnly,
    ReadWrite,
}

impl ArtifactTreeMedia<'_> {
    pub(super) fn open_mutable_file(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &Dir,
        file_name: &str,
    ) -> Result<cap_std::fs::File, ArtifactTreeFailure> {
        self.open_file(owner, directory, file_name, FileAccess::ReadWrite)
    }

    pub(super) fn open_readable_file(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &Dir,
        file_name: &str,
    ) -> Result<cap_std::fs::File, ArtifactTreeFailure> {
        self.open_file(owner, directory, file_name, FileAccess::ReadOnly)
    }

    fn open_file(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &Dir,
        file_name: &str,
        access: FileAccess,
    ) -> Result<cap_std::fs::File, ArtifactTreeFailure> {
        self.open_file_with_backing(owner, directory, file_name, access, ())
    }

    pub(super) fn open_file_with_backing<B>(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &Dir,
        file_name: &str,
        access: FileAccess,
        backing: B,
    ) -> Result<cap_std::fs::File, ArtifactTreeFailure> {
        let open = begin(owner, MediaOperationRole::OpenExisting, 0);
        if let Some(error) = open.fail_before_error() {
            drop(backing);
            open.denied();
            return Err(ArtifactTreeFailure::io(
                ArtifactTreeFailureKind::DeniedBeforeEffect,
                &error,
            ));
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let result = {
            let mut options = cap_std::fs::OpenOptions::new();
            options
                .read(true)
                .write(matches!(access, FileAccess::ReadWrite))
                .follow(FollowSymlinks::No);
            directory.open_with(file_name, &options)
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let result = super::native_component::file(directory, file_name, access);
        drop(backing);
        match result {
            Ok(file) => {
                open.completed(0);
                Ok(file)
            }
            Err(error) => {
                open.denied();
                Err(ArtifactTreeFailure::io(
                    if error.kind() == std::io::ErrorKind::NotFound {
                        ArtifactTreeFailureKind::Absent
                    } else {
                        ArtifactTreeFailureKind::DeniedBeforeEffect
                    },
                    &error,
                ))
            }
        }
    }

    pub(super) fn open_optional_directory(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &ArtifactTreeDirectory,
    ) -> Result<Option<Dir>, ArtifactTreeFailure> {
        let Some((first, remaining)) = directory.components.split_first() else {
            return Self::root(owner, directory.root)
                .try_clone()
                .map(Some)
                .map_err(|error| {
                    ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, &error)
                });
        };
        let Some(mut current) =
            open_optional_directory(owner, Self::root(owner, directory.root), first)?
        else {
            return Ok(None);
        };
        for component in remaining {
            let Some(next) = open_optional_directory(owner, &current, component)? else {
                return Ok(None);
            };
            current = next;
        }
        Ok(Some(current))
    }

    pub(super) fn open_directory(
        &self,
        owner: &FilesystemMediaOwner,
        directory: &ArtifactTreeDirectory,
    ) -> Result<Dir, ArtifactTreeFailure> {
        self.open_components(owner, directory.root, &directory.components)
    }

    pub(super) fn open_components(
        &self,
        owner: &FilesystemMediaOwner,
        root: ArtifactTreeRoot,
        components: &[String],
    ) -> Result<Dir, ArtifactTreeFailure> {
        let Some((first, remaining)) = components.split_first() else {
            return Self::root(owner, root).try_clone().map_err(|error| {
                ArtifactTreeFailure::io(ArtifactTreeFailureKind::DeniedBeforeEffect, &error)
            });
        };
        let mut current = open_directory(owner, Self::root(owner, root), first)?;
        for component in remaining {
            current = open_directory(owner, &current, component)?;
        }
        Ok(current)
    }

    pub(super) fn root(owner: &FilesystemMediaOwner, root: ArtifactTreeRoot) -> &Dir {
        match root {
            ArtifactTreeRoot::Families => owner.families().handle().directory(),
            ArtifactTreeRoot::Staging => owner.staging().handle().directory(),
        }
    }
}
