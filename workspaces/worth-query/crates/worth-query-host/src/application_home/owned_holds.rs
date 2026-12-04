//! Home-owned registry of releasable handles.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub(crate) trait OwnedRuntimeHold {
    /// Releases the resources this handle owns, even across threads.
    fn release(&self);

    /// Suspend any receipt whose original is still retained by the provider.
    fn suspend_publication(&self) {}

    /// Restore the original receipt when close preflight refused.
    fn resume_publication(&self) {}
}

/// The role of a live fork's runtime share during Home close. Dropping a fork
/// releases the share while leaving the recorded fork and frontier pin intact.
pub(super) struct EnvironmentForkCloseLease(Arc<OwnedRuntimeHolds>);

impl EnvironmentForkCloseLease {
    pub(super) const fn owner(&self) -> &Arc<OwnedRuntimeHolds> {
        &self.0
    }
}

impl Drop for EnvironmentForkCloseLease {
    fn drop(&mut self) {
        self.0.environment_forks.fetch_sub(1, Ordering::Relaxed);
    }
}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Every owned handle a Home has issued and not seen dropped.
pub(crate) struct OwnedRuntimeHolds {
    holds: Mutex<Vec<Weak<dyn OwnedRuntimeHold + Send + Sync>>>,
    environment_forks: AtomicUsize,
    /// Seals the opaque handles this Home incarnation's inspections issue.
    inspect_secret: OnceLock<[u8; 32]>,
    /// Names this Home incarnation; no other open, nor a reopen, reuses it.
    instance_id: u64,
}

impl Default for OwnedRuntimeHolds {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnedRuntimeHolds {
    pub(crate) fn new() -> Self {
        Self {
            holds: Mutex::default(),
            environment_forks: AtomicUsize::new(0),
            inspect_secret: OnceLock::new(),
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The process-unique number of this Home incarnation.
    pub(crate) const fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// The secret this Home incarnation seals keyless inspection handles
    /// with, drawn on first use: no other Home, nor this one reopened, has it.
    pub(crate) fn inspect_secret(&self) -> &[u8; 32] {
        self.inspect_secret
            .get_or_init(super::branch_catalog::inspect::draw_secret)
    }

    pub(crate) fn register_shared(&self, hold: Weak<dyn OwnedRuntimeHold + Send + Sync>) {
        let mut holds = self
            .holds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if holds.len() == holds.capacity() {
            holds.retain(|hold| hold.strong_count() != 0);
        }
        holds.push(hold);
    }

    /// Records the runtime share a fork keeps until its handle is released.
    pub(super) fn register_environment_fork(self: &Arc<Self>) -> EnvironmentForkCloseLease {
        self.environment_forks.fetch_add(1, Ordering::Relaxed);
        EnvironmentForkCloseLease(self.clone())
    }

    pub(super) fn has_environment_fork(&self) -> bool {
        self.environment_forks.load(Ordering::Relaxed) != 0
    }

    pub(super) fn suspend_publications(&self) -> SuspendedPublications {
        let holds = self
            .holds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let active = holds.iter().filter_map(Weak::upgrade).collect::<Vec<_>>();
        drop(holds);
        for hold in &active {
            hold.suspend_publication();
        }
        SuspendedPublications(active)
    }

    /// Releases strong state outside the registry lock.
    pub(crate) fn release_all(&self) {
        let holds = std::mem::take(
            &mut *self
                .holds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for hold in holds.into_iter().filter_map(|hold| hold.upgrade()) {
            hold.release();
        }
    }
}

pub(super) struct SuspendedPublications(Vec<Arc<dyn OwnedRuntimeHold + Send + Sync>>);

impl SuspendedPublications {
    pub(super) fn resume(self) {
        for hold in self.0 {
            hold.resume_publication();
        }
    }
}
