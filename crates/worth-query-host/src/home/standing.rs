//! Where live sessions stand: how many sessions stand on each branch, so
//! history retention never truncates a line a session is on. A session's
//! standing is a guard: it is counted when taken and released when dropped,
//! on every path, a panic included. A line being retired admits no session
//! until its deletion has ended, so neither side acts on a stale answer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_id::BranchId;

use super::Core;
use crate::{Error, Unknown};

/// How many live sessions stand on each branch.
#[derive(Default)]
pub(crate) struct Occupancy(Mutex<Counts>);

#[derive(Default)]
struct Counts {
    branches: BTreeMap<BranchId, usize>,
    retiring: BTreeSet<BranchId>,
    pending: usize,
}

struct PendingFork<'a>(&'a Occupancy);

impl Drop for PendingFork<'_> {
    fn drop(&mut self) {
        self.0.counts().pending -= 1;
    }
}

/// One line retention is deleting, released when the deletion has ended.
pub(crate) struct Retiring<'a> {
    occupied: &'a Occupancy,
    line: BranchId,
}

impl Drop for Retiring<'_> {
    fn drop(&mut self) {
        self.occupied.counts().retiring.remove(&self.line);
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

    /// Reserves `line` for deletion, or `None` while a session stands on
    /// it, a fork has yet to seat its session, or another pass has it.
    pub(crate) fn retire(&self, line: BranchId) -> Option<Retiring<'_>> {
        let mut counts = self.counts();
        if counts.pending != 0 || counts.branches.contains_key(&line) {
            return None;
        }
        // Built only once reserved: dropping a guard releases the line.
        let reserved = counts.retiring.insert(line);
        reserved.then(|| Retiring {
            occupied: self,
            line,
        })
    }
}

/// One session's standing on one branch, released when dropped.
pub(crate) struct Standing {
    core: Arc<Core>,
    branch: BranchId,
    // Fixed at the branch's creation. Cancellation removes the reference
    // and grants without moving preview sessions, so remember what they
    // entered, never a right to read it.
    gesture: bool,
    /// The session selection followed by displays. Other handles fix their opening purpose.
    pub(crate) purpose: Option<worth_authz::PurposeId>,
}

impl Standing {
    /// A standing on `branch`, or `None` when the branch is gone or being
    /// retired. Once taken, retention leaves the branch alone.
    pub(crate) fn claim(core: &Arc<Core>, branch: BranchId) -> Result<Option<Self>, Error> {
        let mut counts = core.occupied.counts();
        if counts.retiring.contains(&branch) {
            return Ok(None);
        }
        *counts.branches.entry(branch).or_default() += 1;
        drop(counts);
        let mut standing = Self {
            core: Arc::clone(core),
            branch,
            gesture: false,
            purpose: None,
        };
        let held = core.rel.branch(branch).map_err(Error::from);
        Ok(Unknown::Branch.absent(held)?.map(|reference| {
            standing.gesture = reference.is_gesture();
            standing
        }))
    }

    /// A standing on a branch retention cannot reach yet: main, or a line
    /// forked under [`Occupancy::reserve_fork`].
    pub(crate) fn on(core: &Arc<Core>, branch: BranchId) -> Self {
        *core.occupied.counts().branches.entry(branch).or_default() += 1;
        Self {
            core: Arc::clone(core),
            branch,
            gesture: false,
            purpose: None,
        }
    }

    /// The original standing already prevents retirement. Preserve the
    /// gesture bit even when its branch has since been cancelled.
    pub(crate) fn duplicate(&self) -> Self {
        let mut other = Self::on(&self.core, self.branch);
        other.gesture = self.gesture;
        other.purpose = self.purpose;
        other
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.branch
    }

    pub(crate) fn on_gesture(&self) -> bool {
        self.gesture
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
