//! A branch has its own tag slots. A reader may only name commits it
//! could pin on that branch, and a writer must also be able to commit.

use worth_authz::Ability;
use worth_id::{BranchId, CommitId};

use super::SessionBranches;
use crate::Error;

pub(crate) use worth_query_runtime::TagChange;

impl<P: worth_query_decl::lowering::ProgramScope> SessionBranches<'_, P> {
    pub(crate) fn tag_inner(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error> {
        self.core().require_open()?;
        let opened = self.core().open_view(branch, self.session.reader(), None)?;
        self.core()
            .release_through(&opened.view, || opened.view.branch_tag(slot))
    }

    pub(crate) fn change_tag_inner(
        &self,
        branch: BranchId,
        slot: u32,
        change: TagChange,
    ) -> Result<(), Error>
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
