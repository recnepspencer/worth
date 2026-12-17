//! Opening a branch at another's head: the steps a fork takes, whether it
//! is the whole delta or keeps the future an undo leaves.

use worth_id::BranchId;

use super::root::DbRoot;
use super::splice::{Staged, Step};
use crate::constraints::ForkGrantCeiling;
use crate::git::{BranchRef, DurabilityPolicy, Execution, Sharing};
use crate::Error;

// v2-guard: plain-data
pub(super) struct Opened {
    pub branch: BranchId,
    pub from: BranchId,
    pub durability: DurabilityPolicy,
    pub gesture_of: Option<BranchId>,
    pub pinned: bool,
    pub ceiling: ForkGrantCeiling,
}

impl Opened {
    /// Stages the branch at the head `base` holds for `from`. It needs no
    /// lane: no operation can take one for it before the delta is shown.
    pub(super) fn stage(&self, base: &DbRoot, staged: &mut Staged) -> Result<(), Error> {
        if self.branch.get() != base.next_branch || self.branch.get() == u64::MAX {
            return Err(Error::Corrupt("invalid fork identity or class"));
        }
        let source = *base.reference(self.from)?;
        staged.steps.push(Step::Ref(
            self.branch,
            Some(BranchRef {
                id: self.branch,
                execution: Execution::checked(self.branch, false)?,
                incarnation: base.incarnation,
                movement_generation: 0,
                head: source.head,
                sharing: Sharing::Private,
                durability: self.durability,
                redo_tip: None,
                undo_group: 0,
                clock: source.clock,
                rewinds: 0,
                undo_rewinds: 0,
                gesture: None,
                gesture_of: self.gesture_of,
                pinned: self.pinned,
                reconciled: source.reconciled,
            }),
        ));
        (staged.steps).push(Step::Fork(self.from, self.branch, self.ceiling));
        let derived = base.derived.entry(self.from);
        if let Some(entry) = derived.filter(|entry| entry.head() == source.head) {
            (staged.steps).push(Step::Derived(self.branch, Some(entry.clone())));
        }
        Ok(())
    }
}
