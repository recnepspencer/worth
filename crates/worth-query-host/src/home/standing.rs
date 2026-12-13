//! Where live sessions stand: how many sessions stand on each branch, so
//! history retention never truncates a line a session is on. A session's
//! standing is a guard: it is counted when taken and released when dropped,
//! on every path, a panic included.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;

use super::Core;

/// How many live sessions stand on each branch.
#[derive(Default)]
pub(crate) struct Occupancy(Mutex<Counts>);

#[derive(Default)]
struct Counts {
    branches: BTreeMap<BranchId, usize>,
    pending: usize,
}

struct PendingFork<'a>(&'a Occupancy);

impl Drop for PendingFork<'_> {
    fn drop(&mut self) {
        self.0.counts().pending -= 1;
    }
}

impl Occupancy {
    /// The counts. Every critical section over them is a plain map update
    /// that cannot panic, so a poisoned lock still holds exact counts.
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Publication can wake another session before the new ID returns.
    /// Defer pruning until the last publisher has taken its standing and
    /// can run retention itself. Never hold a lock across a callback.
    pub(crate) fn reserve_fork(&self) -> impl Drop + '_ {
        self.counts().pending += 1;
        PendingFork(self)
    }

    pub(crate) fn is_occupied(&self, branch: BranchId) -> bool {
        let counts = self.counts();
        counts.pending != 0 || counts.branches.contains_key(&branch)
    }
}

/// One session's standing on one branch, released when dropped.
pub(crate) struct Standing {
    core: Arc<Core>,
    branch: BranchId,
}

impl Standing {
    pub(crate) fn on(core: &Arc<Core>, branch: BranchId) -> Self {
        *core.occupied.counts().branches.entry(branch).or_default() += 1;
        Self {
            core: Arc::clone(core),
            branch,
        }
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.branch
    }
}

impl Drop for Standing {
    fn drop(&mut self) {
        let mut counts = self.core.occupied.counts();
        if let Some(count) = counts.branches.get_mut(&self.branch) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.branches.remove(&self.branch);
            }
        }
    }
}
