//! cap-primitives 4.0.3 uses NtCreateFile for relative opens, but reconstructs
//! DOS paths without the verbatim prefix for mkdir, enumeration, unlink and
//! rename. Give those operations only pinned, unambiguous parent directories
//! and single validated components. Never traverse a descendant reparse point.

mod dos_path;

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use cap_std::fs::{Dir, Metadata, MetadataExt, OpenOptions, OpenOptionsExt};
use windows_namespace_request_sys::{FinalPathFlags, QueryFinalPath, QueryVolumeInformation};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use super::{namespace_error, Error, FsMedia};
use dos_path::require_dos_path;

pub(super) fn validate_components(name: &str) -> Result<(), Error> {
    for part in name.split('/') {
        let stem = part.split_once('.').map_or(part, |(stem, _)| stem);
        if part.ends_with('.')
            || matches!(stem, "con" | "prn" | "aux" | "nul")
            || matches!(
                stem.as_bytes(),
                [b'c', b'o', b'm', b'0'..=b'9'] | [b'l', b'p', b't', b'0'..=b'9']
            )
        {
            return Err(Error::InvalidName {
                name: name.to_owned(),
                reason: "Windows device name or trailing dot",
            });
        }
    }
    Ok(())
}

/// MS-FSA 2.1.5.7, Windows behavior note 80: only NTFS persists directory
/// structure on flush. Other file systems can report success doing nothing.
/// Query the opened root, including through mount points. A local volume
/// GUID also excludes SMB shares, which can advertise "NTFS".
pub(super) fn require_local_ntfs(root: &Dir) -> io::Result<()> {
    let query = QueryVolumeInformation::new(root.try_clone()?.into_std_file());
    let volume = query.perform().map_err(io::Error::from)?;
    if volume.filesystem_name().to_string_lossy() != "NTFS" {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "directory durability requires NTFS",
        ));
    }
    QueryFinalPath::new(query.handle().clone())
        .with_flags(FinalPathFlags::VOLUME_NAME_GUID)
        .perform()
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    require_dos_path(root)
}

/// An existing root gets its own handle check in open_path. For a missing
/// root, check the nearest existing ancestor (possibly a mount point)
/// before create_dir_all can leave even the first new component behind.
pub(super) fn require_creation_volume(path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors() {
        let dir = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        match Dir::open_ambient_dir(dir, cap_std::ambient_authority()) {
            Ok(_) if ancestor == path => return Ok(()),
            Ok(parent) => return require_local_ntfs(&parent),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(name) = ancestor.file_name() {
                    dos_path::require_component(name)?;
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

fn ordinary(meta: Metadata) -> io::Result<Metadata> {
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows reparse point in media",
        ));
    }
    Ok(meta)
}

impl FsMedia {
    // The lock and cached appends must keep naming the same file until close.
    pub(super) fn retained_file() -> OpenOptions {
        let mut options = Self::read_write(true);
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        options
    }

    // FILE_FLAG_OPEN_REPARSE_POINT tells cap-primitives to return the
    // link handle itself. Apply it one component at a time: on a multi-part
    // open it would only protect the last one. Deny delete sharing so the
    // directory cannot be renamed between a namespace change and its flush.
    fn walk(&self, dir: &str) -> io::Result<Dir> {
        let mut current = self.root.try_clone()?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        for part in dir.split_terminator('/') {
            let child = current.open_with(part, &options)?;
            if !ordinary(child.metadata().map_err(namespace_error)?)?.is_dir() {
                return Err(io::ErrorKind::NotADirectory.into());
            }
            current = Dir::from_std_file(child.into_std());
        }
        Ok(current)
    }

    pub(super) fn directory(&self, dir: &str) -> io::Result<Dir> {
        let pinned = self.walk(dir)?;
        require_dos_path(&pinned).map_err(namespace_error)?;
        Ok(pinned)
    }

    pub(super) fn open_file(&self, name: &str, options: &OpenOptions) -> io::Result<File> {
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        let dir = self.walk(parent)?;
        let file = dir.open_with(
            leaf,
            options.clone().custom_flags(FILE_FLAG_OPEN_REPARSE_POINT),
        )?;
        ordinary(file.metadata().map_err(namespace_error)?)?;
        Ok(file.into_std())
    }

    pub(super) fn artifact_metadata(&self, name: &str) -> io::Result<Metadata> {
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        ordinary(self.walk(parent)?.symlink_metadata(leaf)?)
    }
}

/// Only a native no-follow lookup of one component can establish absence.
/// A NotFound from a subsequent path operation is a namespace failure.
fn lookup(dir: &Dir, leaf: &str) -> io::Result<Option<Metadata>> {
    match dir.symlink_metadata(leaf) {
        Ok(meta) => ordinary(meta).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn check_publication(dir: &Dir, leaf: &str, staged: &str) -> io::Result<()> {
    lookup(dir, leaf)?;
    lookup(dir, staged)?;
    Ok(())
}

pub(super) fn require_directory(dir: &Dir, leaf: &str) -> io::Result<()> {
    if ordinary(dir.symlink_metadata(leaf).map_err(namespace_error)?)?.is_dir() {
        Ok(())
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}

/// What a removed file is called until its last open handle closes. No
/// artifact name may contain the mark. The length is fixed, so the longest
/// artifact name can be removed too.
const MARK: char = '#';
const TOMBSTONE: &str = "#removed-";
const TOKEN_DIGITS: usize = 16;

pub(super) fn is_tombstone(name: &str) -> bool {
    name.strip_prefix(TOMBSTONE).is_some_and(|token| {
        token.len() == TOKEN_DIGITS
            && token
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Removes the file `leaf`, answering whether it was there. Refuses
/// anything else in place. The caller is the directory's one writer.
///
/// Windows can keep a deleted name in its directory until the last reader
/// of the file closes it, refusing every lookup of it meanwhile. So move the
/// file to a tombstone first, which open readers allow, and delete that. One
/// a crash or an open reader leaves goes with a later removal here.
pub(super) fn remove(dir: &Dir, leaf: &str, tokens: &AtomicU64) -> io::Result<bool> {
    match lookup(dir, leaf)? {
        None => return Ok(false),
        Some(found) if !found.is_file() => return Err(io::ErrorKind::IsADirectory.into()),
        Some(_) => {}
    }
    let marked = marked(dir)?;
    let tombstone = loop {
        let token = tokens.fetch_add(1, Ordering::Relaxed);
        let name = format!("{TOMBSTONE}{token:0TOKEN_DIGITS$x}");
        // NTFS ignores case, and a rename would replace what it finds.
        if !marked.iter().any(|taken| taken.eq_ignore_ascii_case(&name)) {
            break name;
        }
    };
    dir.rename(leaf, dir, &tombstone).map_err(namespace_error)?;
    dir.remove_file(&tombstone).map_err(namespace_error)?;
    if lookup(dir, leaf)?.is_some() {
        return Err(io::Error::other("the name outlived its removal"));
    }
    for left in marked.iter().filter(|name| is_tombstone(name)) {
        // One a reader still holds refuses, and goes when that reader does.
        if matches!(lookup(dir, left), Ok(Some(found)) if found.is_file()) {
            drop(dir.remove_file(left));
        }
    }
    Ok(true)
}

/// The names in `dir` no artifact can have because they start with the
/// mark, those only waiting for a reader to close them included.
fn marked(dir: &Dir) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in dir.entries().map_err(namespace_error)? {
        let name = entry.map_err(namespace_error)?.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(MARK) {
            names.push(name.into_owned());
        }
    }
    Ok(names)
}
