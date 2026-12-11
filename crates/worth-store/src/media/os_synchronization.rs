//! The single place a file or directory flush reaches the operating system.
//!
//! A full flush is power-loss durable: `F_FULLFSYNC` on macOS (a plain
//! `fsync` there only reaches the drive's volatile cache) and `fsync`
//! elsewhere. A barrier flush orders earlier writes before later ones: a
//! plain `fsync` on macOS, which the report marks `Ordered`, and `fdatasync`
//! elsewhere, which is power-loss durable. Every call retries on `EINTR`.
//! The calls go through `rustix`'s safe wrappers, so this file needs no
//! `unsafe`.

use std::io;
use std::os::fd::AsFd;

use crate::{AchievedDurability, SyncStrength};

/// Retries `call` while the kernel reports an interrupted system call.
fn retry_interrupted(mut call: impl FnMut() -> rustix::io::Result<()>) -> io::Result<()> {
    loop {
        match call() {
            Err(rustix::io::Errno::INTR) => continue,
            other => return other.map_err(io::Error::from),
        }
    }
}

/// Flushes a file's bytes at `strength` and reports what that guarantees.
pub(super) fn flush_file<Fd: AsFd>(
    file: Fd,
    strength: SyncStrength,
) -> io::Result<AchievedDurability> {
    let fd = file.as_fd();
    match strength {
        SyncStrength::Full => {
            full(fd)?;
            Ok(AchievedDurability::PowerLoss)
        }
        SyncStrength::Barrier => barrier(fd),
    }
}

/// Flushes a directory so the names created or removed in it survive a
/// crash: `F_FULLFSYNC` on macOS where the file system supports it on a
/// directory (falling back to `fsync` where it refuses), `fsync` elsewhere.
pub(super) fn flush_directory<Fd: AsFd>(dir: Fd) -> io::Result<()> {
    let fd = dir.as_fd();
    directory(fd)
}

#[cfg(target_vendor = "apple")]
fn directory(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<()> {
    use rustix::io::Errno;
    match retry_interrupted(|| rustix::fs::fcntl_fullfsync(fd)) {
        Err(error)
            if [Errno::NOTTY, Errno::INVAL, Errno::NOTSUP, Errno::OPNOTSUPP]
                .into_iter()
                .any(|refused| error.raw_os_error() == Some(refused.raw_os_error())) =>
        {
            retry_interrupted(|| rustix::fs::fsync(fd))
        }
        flushed => flushed,
    }
}

#[cfg(not(target_vendor = "apple"))]
fn directory(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<()> {
    retry_interrupted(|| rustix::fs::fsync(fd))
}

#[cfg(target_vendor = "apple")]
fn full(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<()> {
    retry_interrupted(|| rustix::fs::fcntl_fullfsync(fd))
}

#[cfg(not(target_vendor = "apple"))]
fn full(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<()> {
    retry_interrupted(|| rustix::fs::fsync(fd))
}

#[cfg(target_vendor = "apple")]
fn barrier(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<AchievedDurability> {
    retry_interrupted(|| rustix::fs::fsync(fd))?;
    Ok(AchievedDurability::Ordered)
}

#[cfg(not(target_vendor = "apple"))]
fn barrier(fd: std::os::fd::BorrowedFd<'_>) -> io::Result<AchievedDurability> {
    retry_interrupted(|| rustix::fs::fdatasync(fd))?;
    Ok(AchievedDurability::PowerLoss)
}
