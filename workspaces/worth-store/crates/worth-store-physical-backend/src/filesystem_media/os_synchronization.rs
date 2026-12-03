//! The single OS flush call behind every file and directory synchronization
//! media operation.
//!
//! Every flush names a [`SyncStrength`]. A barrier request falls back to a
//! durable flush when a distinct ordering primitive is unavailable. macOS
//! uses `F_FULLFSYNC` for that fallback.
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
                macos_full_fsync(self)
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
fn macos_full_fsync<Fd: std::os::fd::AsFd>(file: &Fd) -> std::io::Result<()> {
    loop {
        match rustix::fs::fcntl_fullfsync(file) {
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
