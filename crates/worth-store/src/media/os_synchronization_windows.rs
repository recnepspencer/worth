//! Windows file I/O for FsMedia. File::sync_all calls FlushFileBuffers.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

use crate::{AchievedDurability, SyncStrength};

// The caller owns an exclusive handle or holds its lock across both
// the seek and the read or write. Cached append handles also serve reads.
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

pub(super) fn flush_directory(dir: &Dir) -> io::Result<()> {
    // FlushFileBuffers needs GENERIC_WRITE. BACKUP_SEMANTICS permits
    // directories but also opens regular files, so check the actual handle.
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    let handle = dir.open_with(".", &options)?.into_std();
    if !handle.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    handle.sync_all()
}
