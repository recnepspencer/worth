//! The single OS flush call behind every file and directory synchronization
//! media operation.
//!
//! Every flush names a [`SyncStrength`]. `Full` is the power-loss durable
//! flush (`sync_all` / `sync_data`; on macOS Rust's standard library issues
//! `F_FULLFSYNC`). `Barrier` is the strongest safe non-`F_FULLFSYNC` flush
//! where the platform offers one (safe POSIX `rustix::fs::fsync` on macOS,
//! avoiding `F_FULLFSYNC` without violating workspace `#![forbid(unsafe_code)]`);
//! elsewhere it falls back to a flush at least as strong as `fdatasync`
//! (`fdatasync` on other Unix targets, `FlushFileBuffers` on Windows), so
//! `Barrier` never claims less than it does.
//!
//! Under the test-only `volatile-sync-for-tests` feature (debug builds only)
//! the flush itself is skipped while everything around it still runs: the
//! boundary attempt, fault interposition, counters, ordering, and mutation
//! guards. Test crashes are process kills or injected faults, never power
//! loss, and a process kill never loses OS-cached writes, so a real flush adds
//! no behavior any test can observe. Production builds never enable the
//! feature; release builds ignore it even under feature unification.

/// How strongly one synchronization flushes written bytes toward media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStrength {
    /// Power-loss durable flush of the named scope.
    Full,
    /// Write-ordering barrier: earlier writes reach media before later ones.
    /// Power-loss durability is established only where
    /// `BackendCapabilityKind::BarrierFsync` is unsupported, because there the
    /// barrier falls back to a durable flush.
    Barrier,
}

/// Whether this target has an ordering barrier weaker than a full flush.
pub(super) const BARRIER_DISTINCT_FROM_FULL: bool = cfg!(target_os = "macos");

pub(super) trait OsSynchronization {
    fn flush_state(&self) -> std::io::Result<()>;
    fn flush_data(&self) -> std::io::Result<()>;
    fn flush_barrier(&self) -> std::io::Result<()>;
}

macro_rules! os_synchronization_for {
    ($file:ty) => {
        impl OsSynchronization for $file {
            fn flush_state(&self) -> std::io::Result<()> {
                self.sync_all()
            }

            fn flush_data(&self) -> std::io::Result<()> {
                self.sync_data()
            }

            #[cfg(target_os = "macos")]
            fn flush_barrier(&self) -> std::io::Result<()> {
                match macos_barrier_fsync(self) {
                    Ok(()) => Ok(()),
                    Err(error) if is_macos_barrier_unsupported(&error) => self.sync_data(),
                    Err(error) => Err(error),
                }
            }

            #[cfg(all(unix, not(target_os = "macos")))]
            fn flush_barrier(&self) -> std::io::Result<()> {
                self.sync_data()
            }

            #[cfg(not(unix))]
            fn flush_barrier(&self) -> std::io::Result<()> {
                self.sync_all()
            }
        }
    };
}

os_synchronization_for!(std::fs::File);
os_synchronization_for!(cap_std::fs::File);

#[cfg(target_os = "macos")]
fn macos_barrier_fsync<Fd: std::os::fd::AsFd>(file: &Fd) -> std::io::Result<()> {
    loop {
        match rustix::fs::fsync(file) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let error = std::io::Error::from(error);
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn is_macos_barrier_unsupported(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Unsupported
        || matches!(
            error.raw_os_error(),
            Some(libc::ENOTSUP | libc::ENOTTY | libc::EINVAL)
        )
}

/// Flushes file state (data and metadata), or a directory sync handle.
pub(super) fn synchronize_state<F: OsSynchronization>(
    file: &F,
    strength: SyncStrength,
) -> std::io::Result<()> {
    if VOLATILE {
        return Ok(());
    }
    match strength {
        SyncStrength::Full => file.flush_state(),
        SyncStrength::Barrier => file.flush_barrier(),
    }
}

/// Flushes file data.
pub(super) fn synchronize_data<F: OsSynchronization>(
    file: &F,
    strength: SyncStrength,
) -> std::io::Result<()> {
    if VOLATILE {
        return Ok(());
    }
    match strength {
        SyncStrength::Full => file.flush_data(),
        SyncStrength::Barrier => file.flush_barrier(),
    }
}

const VOLATILE: bool = cfg!(all(feature = "volatile-sync-for-tests", debug_assertions));
