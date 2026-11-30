//! A branch's group state as one read sees it.

use super::branch_state::BranchGroupState;

/// A branch's group state as of one commit: the maintained state itself
/// when no later group lineage applies to it, else one forked behind its head.
#[derive(Debug)]
pub enum GroupStateAt<'state> {
    Head(&'state BranchGroupState),
    Past(BranchGroupState),
}

impl std::ops::Deref for GroupStateAt<'_> {
    type Target = BranchGroupState;

    fn deref(&self) -> &BranchGroupState {
        match self {
            Self::Head(state) => state,
            Self::Past(state) => state,
        }
    }
}
