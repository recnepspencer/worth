use crate::history::dag::{admit_merge, MergeClaim, MergeParentsDenial};
use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};

/// The ordered parents of a merge commit. They are two different retained
/// commits of one World: the mainline its reference was on, then the commit
/// merged into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeParents {
    /// Out of line, so a commit that merges nothing is no larger for it.
    parents: Box<[CompositeCommitIdentity; 2]>,
}

impl MergeParents {
    /// `selected` is the commit the moving reference selects. The caller holds
    /// whatever keeps `source_retained` true until the merge is recorded.
    pub(crate) fn admit(
        owner: RuntimeWorldOwnerIdentity,
        selected: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
        source_retained: bool,
    ) -> Result<Self, MergeParentsDenial> {
        let parents = admit_merge(MergeClaim {
            selected: selected.ordinal(),
            mainline: selected.ordinal(),
            source: source.ordinal(),
            same_owner: selected.owner_identity() == owner && source.owner_identity() == owner,
            source_retained,
        })?;
        debug_assert_eq!(
            (parents.mainline(), parents.source()),
            (selected.ordinal(), source.ordinal())
        );
        Ok(Self {
            parents: Box::new([selected.clone(), source.clone()]),
        })
    }

    /// The first parent: what the reference selected before the merge.
    pub fn mainline(&self) -> &CompositeCommitIdentity {
        &self.parents[0]
    }

    /// The second parent: the commit merged into the mainline.
    pub fn source(&self) -> &CompositeCommitIdentity {
        &self.parents[1]
    }
}

use worth_execution::report::Disposition::{CorrectInput, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::AfterBasisAdvance;

crate::denial_report::world_denial_report!(MergeParentsDenial, "merge_parents", {
    Self::ForeignOwner => (
        "foreign_owner",
        "The merged commit belongs to another World.",
        (Authorization, Reauthorize)
    ),
    Self::MainlineMoved => (
        "mainline_moved",
        "The branch no longer selects the merge's first parent.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::SourceUnavailable => (
        "source_unavailable",
        "The merged commit is not retained.",
        (NotFound, Final)
    ),
    Self::SameCommit => (
        "same_commit",
        "A commit cannot be merged into itself.",
        (InvalidInput, CorrectInput)
    ),
});
