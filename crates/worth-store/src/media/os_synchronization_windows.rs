//! Windows file I/O for FsMedia. File::sync_all calls FlushFileBuffers.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt};
use windows_namespace_request_sys::{FinalPathFlags, QueryFinalPath, QueryVolumeInformation};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

use crate::{AchievedDurability, SyncStrength};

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
    let path = QueryFinalPath::new(query.handle().clone())
        .with_flags(FinalPathFlags::VOLUME_NAME_GUID)
        .perform()
        .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?;
    // cap-std uses Win32 paths for rename and removal. Avoid a verbatim
    // root that would name a different directory under Win32 normalization.
    if path
        .to_string_lossy()
        .split('\\')
        .any(|part| part.ends_with(['.', ' ']))
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ambiguous Windows directory path",
        ));
    }
    Ok(())
}

// Reads and uncached writes each own a fresh handle. Cached append handles
// are held under their per-file mutex throughout the seek and write.
pub(super) fn read_exact_at(mut file: &File, bytes: &mut [u8], offset: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(bytes)
}

pub(super) fn write_all_at(mut file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(bytes)
}

pub(super) fn flush_file(file: &File, _: SyncStrength) -> io::Result<AchievedDurability> {
    file.sync_all()?;
    Ok(AchievedDurability::PowerLoss)
}

pub(super) fn flush_directory(root: &Dir, dir: &str) -> io::Result<()> {
    // FlushFileBuffers needs GENERIC_WRITE. BACKUP_SEMANTICS permits
    // directories but also opens regular files, so check the actual handle.
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    let handle = root.open_with(dir, &options)?.into_std();
    if !handle.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    handle.sync_all()
}
