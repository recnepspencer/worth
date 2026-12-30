//! A branch has its own tag slots. A reader may only name commits it
//! could pin on that branch, and a writer must also be able to commit.

use worth_authz::Ability;
use worth_id::{BranchId, CommitId};

use super::SessionBranches;
use crate::Error;

/// A compare-and-swap on one tag. Creation expects an empty slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagChange {
    Create(CommitId),
    Move { expected: CommitId, to: CommitId },
    Delete { expected: CommitId },
}

impl<P> SessionBranches<'_, P> {
    /// The commit in `slot`, or none when empty or outside this branch's
    /// history. A hidden branch refuses exactly like a missing branch.
    pub fn tag(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error> {
        self.core().require_open()?;
        let opened = self.core().open_view(branch, self.session.reader(), None)?;
        self.core()
            .release_through(&opened.view, || opened.view.branch_tag(slot))
    }

    /// Atomically creates, moves or deletes a tag. A stale comparison
    /// refuses with `REL_TAG_MOVED` without disclosing the current target.
    pub fn change_tag(&self, branch: BranchId, slot: u32, change: TagChange) -> Result<(), Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.require(branch, Ability::Enter)?;
        let (expected, target) = match change {
            TagChange::Create(to) => (None, Some(to)),
            TagChange::Move { expected, to } => (Some(expected), Some(to)),
            TagChange::Delete { expected } => (Some(expected), None),
        };
        self.core()
            .rel
            .change_branch_tag(branch, self.session.reader(), slot, expected, target)?;
        Ok(())
    }
}
