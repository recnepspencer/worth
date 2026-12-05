//! Home-owned registry of releasable handles.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use worth_query_execution::facade::product::{
    WorthQueryApplicationProductBranchCloseDenial, WorthQueryProductBranch,
    WorthQueryProductBranchCloseReceipt,
};

type Held = Weak<dyn OwnedRuntimeHold + Send + Sync>;

#[derive(Default)]
struct RuntimeHoldRegistry {
    shared: Vec<Held>,
    by_branch: BTreeMap<WorthQueryProductBranch, BTreeMap<usize, Held>>,
}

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
    holds: Mutex<RuntimeHoldRegistry>,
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
        register(&mut holds.shared, hold);
    }

    /// Register a watch before selecting its branch. Its guard also removes
    /// the entry when selection refuses or the consumer drops the watch.
    pub(crate) fn register_branch(
        self: &Arc<Self>,
        branch: WorthQueryProductBranch,
        hold: Held,
    ) -> BranchRuntimeHold {
        self.holds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_branch
            .entry(branch)
            .or_default()
            .insert(hold_key(&hold), hold.clone());
        BranchRuntimeHold {
            owner: Arc::downgrade(self),
            branch,
            hold,
        }
    }

    /// Release only the holds of the exact occurrence World just retired.
    pub(crate) fn finish_branch_close(
        &self,
        branch: WorthQueryProductBranch,
        outcome: Result<
            WorthQueryProductBranchCloseReceipt,
            WorthQueryApplicationProductBranchCloseDenial,
        >,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        if outcome.is_ok()
            || matches!(
                outcome,
                Err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(_))
            )
        {
            self.release_branch_holds(branch);
        }
        outcome
    }

    pub(super) fn release_branch_holds(&self, branch: WorthQueryProductBranch) {
        let holds = self
            .holds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_branch
            .remove(&branch);
        release(holds.into_iter().flat_map(BTreeMap::into_values));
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
        let active = holds
            .shared
            .iter()
            .chain(holds.by_branch.values().flat_map(BTreeMap::values))
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        drop(holds);
        for hold in &active {
            hold.suspend_publication();
        }
        SuspendedPublications(active)
    }

    /// Releases strong state outside the registry lock.
    pub(crate) fn release_all(&self) {
        let (shared, by_branch) = {
            let mut holds = self
                .holds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                std::mem::take(&mut holds.shared),
                std::mem::take(&mut holds.by_branch),
            )
        };
        release(
            shared
                .into_iter()
                .chain(by_branch.into_values().flat_map(BTreeMap::into_values)),
        );
    }
}

fn register(holds: &mut Vec<Held>, hold: Held) {
    if holds.len() == holds.capacity() {
        holds.retain(|hold| hold.strong_count() != 0);
    }
    holds.push(hold);
}

fn release(holds: impl IntoIterator<Item = Held>) {
    for hold in holds.into_iter().filter_map(|hold| hold.upgrade()) {
        hold.release();
    }
}

/// The registration lives exactly as long as the watch and never owns the Home.
pub(crate) struct BranchRuntimeHold {
    owner: Weak<OwnedRuntimeHolds>,
    branch: WorthQueryProductBranch,
    hold: Held,
}

fn hold_key(hold: &Held) -> usize {
    // The weak references in the guard and registry keep this allocation's address unique.
    hold.as_ptr().cast::<()>() as usize
}

impl Drop for BranchRuntimeHold {
    fn drop(&mut self) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let mut holds = owner
            .holds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let std::collections::btree_map::Entry::Occupied(mut branch) =
            holds.by_branch.entry(self.branch)
        {
            branch.get_mut().remove(&hold_key(&self.hold));
            if branch.get().is_empty() {
                branch.remove();
            }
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
