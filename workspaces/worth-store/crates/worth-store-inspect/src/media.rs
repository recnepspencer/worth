use std::ffi::OsStr;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, Metadata, OpenOptions},
};

use crate::{InspectionDenial as Denial, InspectionDenialKind as Kind};

mod snapshot;

pub(crate) use snapshot::MediaSnapshot;

pub(crate) struct Media {
    root: Dir,
}

pub(crate) struct Artifact {
    file: File,
    initial: Metadata,
    subject: &'static str,
}

impl Media {
    pub(crate) fn require_unchanged(&self, observed: MediaSnapshot) -> Result<(), Denial> {
        if MediaSnapshot::capture(self)? != observed {
            return Err(Denial::new(Kind::MediaChanged, "artifact_inventory"));
        }
        Ok(())
    }

    pub(crate) fn open(path: &Path) -> Result<Self, Denial> {
        const SUBJECT: &str = "store_root";
        if path.as_os_str().is_empty() {
            return Err(untrusted(SUBJECT));
        }
        let absolute = std::path::absolute(path).map_err(|error| Denial::io(SUBJECT, error))?;
        // Resolve caller-supplied ancestors before confining reads to the
        // selected Store directory. The Store entry itself must be a directory.
        let root = match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => {
                let parent = Dir::open_ambient_dir(parent, ambient_authority())
                    .map_err(|error| Denial::io(SUBJECT, error))?;
                open_child_dir(&parent, name, SUBJECT)?
            }
            _ => Dir::open_ambient_dir(absolute, ambient_authority())
                .map_err(|error| Denial::io(SUBJECT, error))?,
        };
        Ok(Self { root })
    }

    pub(crate) fn directory(&self, path: &Path, subject: &'static str) -> Result<Dir, Denial> {
        let mut dir = self
            .root
            .try_clone()
            .map_err(|error| Denial::io(subject, error))?;
        for component in path.components() {
            let Component::Normal(name) = component else {
                return Err(untrusted(subject));
            };
            dir = open_child_dir(&dir, name, subject)?;
        }
        Ok(dir)
    }

    pub(crate) fn artifact(&self, path: &Path, subject: &'static str) -> Result<Artifact, Denial> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(untrusted(subject));
        };
        let dir = self.directory(parent, subject)?;
        open_child_file(&dir, name, subject)
    }

    pub(crate) fn read(
        &self,
        path: &Path,
        max_bytes: usize,
        subject: &'static str,
    ) -> Result<Vec<u8>, Denial> {
        let mut artifact = self.artifact(path, subject)?;
        let bytes = usize::try_from(artifact.len()).map_err(|_| Denial::memory(subject))?;
        let result = artifact.read_at(0, bytes, max_bytes)?;
        artifact.finish()?;
        Ok(result)
    }
}

impl Artifact {
    pub(crate) fn open_external(
        parent: &Path,
        name: &OsStr,
        subject: &'static str,
    ) -> Result<Self, Denial> {
        let dir = Dir::open_ambient_dir(parent, ambient_authority())
            .map_err(|error| Denial::io(subject, error))?;
        open_child_file(&dir, name, subject)
    }

    pub(crate) fn len(&self) -> u64 {
        self.initial.len()
    }

    pub(crate) fn read_at(
        &mut self,
        offset: u64,
        bytes: usize,
        max_bytes: usize,
    ) -> Result<Vec<u8>, Denial> {
        if bytes > max_bytes {
            return Err(Denial::memory(self.subject));
        }
        if offset
            .checked_add(bytes as u64)
            .is_none_or(|end| end > self.len())
        {
            return Err(Denial::damaged(self.subject));
        }
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(bytes)
            .map_err(|_| Denial::memory(self.subject))?;
        buffer.resize(bytes, 0);
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|error| Denial::io(self.subject, error))?;
        self.read_exact(&mut buffer)?;
        Ok(buffer)
    }

    pub(crate) fn read_exact(&mut self, bytes: &mut [u8]) -> Result<(), Denial> {
        self.file
            .read_exact(bytes)
            .map_err(|error| Denial::io(self.subject, error))
    }

    pub(crate) fn finish(&self) -> Result<(), Denial> {
        let final_metadata = self
            .file
            .metadata()
            .map_err(|error| Denial::io(self.subject, error))?;
        validate_file(&final_metadata, self.subject)?;
        if !same_file_version(&self.initial, &final_metadata) {
            return Err(Denial::new(Kind::MediaChanged, self.subject));
        }
        Ok(())
    }
}

impl Read for Artifact {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.file.read(bytes)
    }
}

fn open_child_dir(dir: &Dir, name: &OsStr, subject: &'static str) -> Result<Dir, Denial> {
    let metadata = dir
        .symlink_metadata(name)
        .map_err(|error| Denial::io(subject, error))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(untrusted(subject));
    }
    let opened = dir
        .open_dir_nofollow(name)
        .map_err(|_| untrusted(subject))?;
    let held = opened
        .dir_metadata()
        .map_err(|error| Denial::io(subject, error))?;
    if !same_identity(&metadata, &held) {
        return Err(Denial::new(Kind::MediaChanged, subject));
    }
    Ok(opened)
}

fn open_child_file(dir: &Dir, name: &OsStr, subject: &'static str) -> Result<Artifact, Denial> {
    let named = dir
        .symlink_metadata(name)
        .map_err(|error| Denial::io(subject, error))?;
    validate_file(&named, subject)?;
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = dir
        .open_with(name, &options)
        .map_err(|_| untrusted(subject))?;
    let initial = file
        .metadata()
        .map_err(|error| Denial::io(subject, error))?;
    validate_file(&initial, subject)?;
    if !same_file_version(&named, &initial) {
        return Err(Denial::new(Kind::MediaChanged, subject));
    }
    Ok(Artifact {
        file,
        initial,
        subject,
    })
}

fn validate_file(metadata: &Metadata, subject: &'static str) -> Result<(), Denial> {
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.nlink() != 1 {
        return Err(untrusted(subject));
    }
    Ok(())
}

fn same_identity(left: &Metadata, right: &Metadata) -> bool {
    left.dev() == right.dev() && left.ino() == right.ino()
}

fn same_file_version(left: &Metadata, right: &Metadata) -> bool {
    same_identity(left, right)
        && left.len() == right.len()
        && left.modified().ok() == right.modified().ok()
}

fn untrusted(subject: &'static str) -> Denial {
    Denial::new(Kind::UntrustedMedia, subject)
}
