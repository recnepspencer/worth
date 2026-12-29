//! Opening a branch at another's head: the steps a fork takes, whether it
//! is the whole delta or keeps the future an undo leaves.

use worth_id::BranchId;

use super::root::DbRoot;
use super::splice::{Staged, Step};
use crate::constraints::ForkGrantCeiling;
use crate::git::{BranchRef, DurabilityPolicy, Execution, Sharing};
use crate::Error;
use worth_authz::RefOrigin;

// v2-guard: plain-data
pub(super) struct Opened {
    pub feature: bool,
    pub branch: BranchId,
    pub from: BranchId,
    pub origin: RefOrigin,
    pub durability: DurabilityPolicy,
    pub gesture_of: Option<BranchId>,
    pub pinned: bool,
    pub ceiling: ForkGrantCeiling,
}

impl Opened {
    pub(super) fn stage(
        &self,
        base: &DbRoot,
        schema: &crate::schema::Schema,
        staged: &mut Staged,
        next: &mut u64,
    ) -> Result<(), Error> {
        if self.branch.get() != *next || self.branch.get() == u64::MAX {
            return Err(Error::Corrupt("invalid fork identity or class"));
        }
        *next += 1;
        let source = match self.origin {
            RefOrigin::BranchHead => *base.reference(self.from)?,
            RefOrigin::LandedCommit if staged.branch == Some(self.from) => {
                staged.current(base, self.from)?
            }
            RefOrigin::LandedCommit => return Err(Error::Corrupt("missing landing for fork")),
        };
        if self.feature
            && (!source.dispatches()
                || self.durability != DurabilityPolicy::PowerLossDurable
                || self.pinned
                || self.gesture_of.is_some()
                || self.origin != RefOrigin::BranchHead)
        {
            return Err(Error::Corrupt("invalid feature fork"));
        }
        staged.steps.push(Step::Ref(
            self.branch,
            Some(BranchRef {
                id: self.branch,
                execution: Execution::checked(self.branch, self.feature)?,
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
        (staged.steps).push(Step::Fork(
            worth_id::BranchTransition {
                from: self.from,
                branch: self.branch,
            },
            self.ceiling,
        ));
        let derived = match self.origin {
            RefOrigin::BranchHead => base.derived.entry(self.from),
            RefOrigin::LandedCommit => staged
                .steps
                .iter()
                .rev()
                .find_map(|step| {
                    if let Step::Derived(branch, entry) = step
                        && *branch == self.from
                    {
                        Some(entry.as_ref())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| base.derived.entry(self.from)),
        };
        // Genesis has no catalog entry yet, but its empty graph is known.
        let fork = match derived {
            Some(entry) if entry.head() == source.head => Some(entry.clone()),
            None if self.gesture_of.is_some()
                && source.clock == 0
                && !schema.derived().is_empty() =>
            {
                Some(crate::derived::BranchDerived::empty(
                    source.head,
                    &base.pages,
                ))
            }
            _ => None,
        };
        if let Some(mut fork) = fork {
            fork.gesture = self.gesture_of.map(|_| {
                std::sync::Arc::new(crate::derived::Gesture::opened(
                    source.head,
                    source.movement_generation,
                ))
            });
            staged.steps.push(Step::Derived(self.branch, Some(fork)));
        }
        Ok(())
    }
}
