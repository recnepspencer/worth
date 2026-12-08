//! Read-only artifact access for diagnostics without a serving runtime.
use std::{
    ffi::OsString,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use worth_store_physical_format::store_namespace::{
    StableStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceRelativeRole,
    STORE_NAMESPACE_IDENTITY_RECORD_LENGTH,
};

use super::path::ArtifactTreeRoot;
use super::{ArtifactTreeDirectory, ArtifactTreeFile, InspectionSourceVersion};

pub struct ReadOnlyArtifactTree {
    root: Dir,
    families: Dir,
}

pub struct ArtifactDirectoryScan(cap_std::fs::ReadDir);

impl Iterator for ArtifactDirectoryScan {
    type Item = io::Result<OsString>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0
            .next()
            .map(|entry| entry.map(|entry| entry.file_name()))
    }
}

impl ReadOnlyArtifactTree {
    /// Holds only read capabilities and creates no lease or staging file.
    pub fn open(path: &Path) -> io::Result<Self> {
        let absolute = std::path::absolute(path)?;
        let root = match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => {
                Dir::open_ambient_dir(parent, cap_std::ambient_authority())?
                    .open_dir_nofollow(name)?
            }
            _ => Dir::open_ambient_dir(absolute, cap_std::ambient_authority())?,
        };
        let families = root.open_dir_nofollow("families")?;
        Ok(Self { root, families })
    }

    pub fn read_identity(&self) -> io::Result<StableStoreIdentity> {
        let (name, directories) = StoreNamespaceRelativeRole::IdentityRecord
            .components()
            .split_last()
            .expect("identity record has a name");
        let mut directory = self.root.try_clone()?;
        for component in directories {
            directory = directory.open_dir_nofollow(component)?;
        }
        let mut bytes = [0; STORE_NAMESPACE_IDENTITY_RECORD_LENGTH];
        let mut file = open_file(&directory, name)?;
        if file.metadata()?.len() != bytes.len() as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        file.read_exact(&mut bytes)?;
        StoreNamespaceIdentityRecord::decode(&bytes)
            .map(|(record, _)| record.published_identity())
            .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub fn file_length(&self, artifact: &ArtifactTreeFile) -> io::Result<u64> {
        Ok(self.open_artifact(artifact)?.metadata()?.len())
    }

    pub fn scan(&self, directory: &ArtifactTreeDirectory) -> io::Result<ArtifactDirectoryScan> {
        self.directory(directory)?
            .entries()
            .map(ArtifactDirectoryScan)
    }

    pub fn read_at(
        &self,
        artifact: &ArtifactTreeFile,
        offset: u64,
        destination: &mut [u8],
    ) -> io::Result<(u64, InspectionSourceVersion)> {
        let mut file = self.open_artifact(artifact)?;
        let before = file.metadata()?;
        let version = InspectionSourceVersion::from_file(&file)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut actual = 0;
        while actual < destination.len() {
            let count = file.read(&mut destination[actual..])?;
            if count == 0 {
                break;
            }
            actual += count;
        }
        let after = file.metadata()?;
        if !same_version(&before, &after)
            || !same_version(&before, &self.open_artifact(artifact)?.metadata()?)
        {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok((actual as u64, version))
    }

    fn open_artifact(&self, artifact: &ArtifactTreeFile) -> io::Result<File> {
        open_file(&self.directory(&artifact.directory)?, &artifact.file_name)
    }

    fn directory(&self, directory: &ArtifactTreeDirectory) -> io::Result<Dir> {
        if directory.root != ArtifactTreeRoot::Families {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut current = self.families.try_clone()?;
        for component in directory.components.iter() {
            current = current.open_dir_nofollow(component)?;
        }
        Ok(current)
    }
}

fn open_file(directory: &Dir, name: &str) -> io::Result<File> {
    let named = directory.symlink_metadata(name)?;
    require_regular_unaliased(&named)?;
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = directory.open_with(name, &options)?;
    let opened = file.metadata()?;
    require_regular_unaliased(&opened)?;
    if !same_version(&named, &opened) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(file)
}

fn require_regular_unaliased(metadata: &Metadata) -> io::Result<()> {
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn same_version(left: &Metadata, right: &Metadata) -> bool {
    left.dev() == right.dev()
        && left.ino() == right.ino()
        && left.len() == right.len()
        && left.nlink() == right.nlink()
        && left
            .modified()
            .ok()
            .zip(right.modified().ok())
            .is_some_and(|(a, b)| a == b)
}
