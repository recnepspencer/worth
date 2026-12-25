//! Windows file I/O for FsMedia. File::sync_all calls FlushFileBuffers.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

use crate::{AchievedDurability, SyncStrength};

const ERROR_LOCK_VIOLATION: i32 = 33;

// Reads and uncached writes each own a fresh handle. Cached append handles
// are held under their per-file mutex throughout the seek and write.
pub(super) fn read_exact_at(mut file: &File, bytes: &mut [u8], offset: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    match file.read_exact(bytes) {
        // Locks are mandatory here. The writer excludes snapshot readers
        // from an index it still reads itself: wait until that ends.
        Err(error) if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION) => {
            file.lock_shared()?;
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(bytes)
        }
        read => read,
    }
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
