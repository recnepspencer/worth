//! Extent arena files this executor has seen on media.
//!
//! A write into a freshly allocated extent targets an arena file that either
//! already exists (an arena reused by later allocations) or must be created
//! (its first extent). Telling the two apart opens the arena file. The
//! executor is the only in-runtime route that creates or removes record
//! artifacts, and an arena an allocation admits holds that live reservation,
//! so it cannot be retired while the allocation lasts: once an arena is seen
//! on media it stays there until this executor removes it. The probe therefore
//! runs once per arena instead of once per extent frame. A range write denied
//! before its effect forgets its arena too, so an arena missing from media is
//! probed again rather than trusted (`specs/lean/range_write_handle`).

use std::collections::BTreeSet;
use std::sync::Mutex;

use worth_store_physical_format::RecordArtifactFile;

/// Arenas confirmed on media and not removed since.
pub(super) struct ExtentArenaPresence {
    present: Mutex<BTreeSet<u64>>,
}

impl ExtentArenaPresence {
    pub(super) const fn new() -> Self {
        Self {
            present: Mutex::new(BTreeSet::new()),
        }
    }

    /// Whether `artifact` is an extent arena on media: remembered, or else
    /// confirmed by `probe` and then remembered.
    pub(super) fn exists(
        &self,
        artifact: RecordArtifactFile,
        probe: impl FnOnce() -> bool,
    ) -> bool {
        let RecordArtifactFile::ExtentArena { arena } = artifact else {
            return probe();
        };
        if self.lock().contains(&arena) {
            return true;
        }
        let present = probe();
        if present {
            self.lock().insert(arena);
        }
        present
    }

    /// Forgets `artifact` before this executor removes it, so a later write
    /// probes again whatever the removal's outcome.
    pub(super) fn forget(&self, artifact: RecordArtifactFile) {
        if let RecordArtifactFile::ExtentArena { arena } = artifact {
            self.lock().remove(&arena);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<u64>> {
        self.present
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
