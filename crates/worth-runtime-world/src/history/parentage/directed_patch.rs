//! The one directed edge of history a commit applies or compensates.
use worth_foundational::facade::HomeIncarnationDomain;

use crate::identity::CompositeCommitIdentity;
use worth_runtime_world_history_dag::facade::CommitParentEdge;

/// What a commit does with the patch it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PatchDirection {
    /// The commit carries the patch's events under their own identities and
    /// authors none.
    Forward,
    /// The commit authors the patch's opposite, under identities of its own.
    Compensate,
    /// The commit authors the patch again, under identities of its own.
    Reapply,
}

impl PatchDirection {
    /// Whether the commit's change is events of its own.
    pub const fn authors(self) -> bool {
        match self {
            Self::Forward => false,
            Self::Compensate | Self::Reapply => true,
        }
    }
}

/// A patch as the commit that uses it names it. A picked merge names which
/// parent it was picked against, because each gives another patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DirectedPatchId {
    pub origin_home: HomeIncarnationDomain,
    pub commit: CompositeCommitIdentity,
    pub parent_edge: CommitParentEdge,
    pub direction: PatchDirection,
}

/// The patch a commit uses. Both ends of its edge stay retained, and neither is
/// folded into another commit, for as long as the commit is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DirectedPatch {
    pub(crate) commit: CompositeCommitIdentity,
    pub(crate) parent: CompositeCommitIdentity,
    pub(crate) edge: CommitParentEdge,
    pub(crate) direction: PatchDirection,
}

impl DirectedPatch {
    pub(crate) const fn identified(&self, origin_home: HomeIncarnationDomain) -> DirectedPatchId {
        DirectedPatchId {
            origin_home,
            commit: self.commit,
            parent_edge: self.edge,
            direction: self.direction,
        }
    }
}
