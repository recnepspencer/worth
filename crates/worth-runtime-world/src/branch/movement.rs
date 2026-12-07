//! What a publication does to the reference it moves, beyond its own change.
use super::ProductBranchObservation;
use crate::history::PatchDirection;
use crate::identity::CompositeCommitIdentity;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};
use worth_runtime_world_history_dag::facade::CommitParentEdge;

/// Bound to the expected head it moves, so the two cannot be mixed.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProductBranchMovement {
    /// The commit drawn on. The retained observation keeps it until then.
    source: Option<Box<MovementSource>>,
    decision: Option<ReferenceMoveDecision>,
}

/// A commit beside the moving head, and what the movement does with it.
#[derive(Debug, Clone)]
pub(crate) struct MovementSource {
    pub(crate) observed: ProductBranchObservation,
    pub(crate) role: MovementRole,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum MovementRole {
    /// It becomes the second parent.
    Merged,
    /// Its change against one of its parents is applied or compensated.
    Patched(CommitParentEdge, PatchDirection),
}

/// How a settlement commit draws on another commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettlementMovementKind {
    /// Two-parent merge recording the source as second parent.
    Merged,
    /// Single-parent directed patch (pick, revert, or reapply).
    Patched(CommitParentEdge, PatchDirection),
}

/// Why a head cannot be merged into another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProductBranchMergeDenial {
    ForeignOwner,
    SameCommit,
}

impl ProductBranchObservation {
    /// Make a publication on this head a merge of `source`'s commit.
    ///
    /// The commit records `self` as its first parent and `source` as its
    /// second. The caller's change is the merged result.
    pub fn merging(self, source: Self) -> Result<Self, ProductBranchMergeDenial> {
        if source.owner_identity() != self.owner_identity() {
            return Err(ProductBranchMergeDenial::ForeignOwner);
        }
        if source.selected_commit() == self.selected_commit() {
            return Err(ProductBranchMergeDenial::SameCommit);
        }
        Ok(self.drawing_on(source, MovementRole::Merged))
    }

    /// The source head of the incoming merge under this exact admitted decision.
    pub fn settlement_merge_source(
        &self,
        decision: &ReferenceMoveDecision,
    ) -> Option<&CompositeCommitIdentity> {
        self.settlement_source(decision)
            .filter(|(_, kind)| *kind == SettlementMovementKind::Merged)
            .map(|(source, _)| source)
    }

    /// The source commit and movement kind of an incoming merge or directed
    /// patch under this exact admitted decision.
    pub fn settlement_source(
        &self,
        decision: &ReferenceMoveDecision,
    ) -> Option<(&CompositeCommitIdentity, SettlementMovementKind)> {
        let source = self.movement_source()?;
        if decision.scope.move_kind != ReferenceMoveKind::Merge
            || self.move_decision() != Some(decision)
        {
            return None;
        }
        let kind = match source.role {
            MovementRole::Merged => SettlementMovementKind::Merged,
            MovementRole::Patched(edge, direction) => {
                SettlementMovementKind::Patched(edge, direction)
            }
        };
        Some((source.observed.selected_commit(), kind))
    }

    /// The selected commit's second parent: the head a merge recorded it from.
    pub fn merged_source(&self) -> Option<&CompositeCommitIdentity> {
        self.snapshot().commit().parent().merged_source()
    }

    /// The commit whose patch the selected commit picked, reverted or applied
    /// again, and which of those it did.
    pub fn patched(&self) -> Option<(CompositeCommitIdentity, PatchDirection)> {
        let patch = self.snapshot().commit().patch()?;
        Some((patch.commit, patch.direction))
    }

    /// Which parent of the patched commit the selected commit's patch was
    /// taken against: a merge's change against either of its parents differs.
    pub fn patched_edge(&self) -> Option<CommitParentEdge> {
        Some(self.snapshot().commit().patch()?.edge)
    }

    /// Make a publication on this head use the patch of `commit` against one of
    /// its parents. The commit records the patch and has `self` as its only
    /// parent. The caller's change is the patched result.
    pub fn using_patch(
        self,
        commit: Self,
        edge: CommitParentEdge,
        direction: PatchDirection,
    ) -> Result<Self, ProductBranchMergeDenial> {
        if commit.owner_identity() != self.owner_identity() {
            return Err(ProductBranchMergeDenial::ForeignOwner);
        }
        Ok(self.drawing_on(commit, MovementRole::Patched(edge, direction)))
    }

    fn drawing_on(mut self, observed: Self, role: MovementRole) -> Self {
        self.movement.source = Some(Box::new(MovementSource { observed, role }));
        self.movement.decision = None;
        self
    }

    /// Bind a decision World has admitted for a move of this exact head.
    pub(crate) fn with_decision(mut self, decision: ReferenceMoveDecision) -> Self {
        self.movement.decision = Some(decision);
        self
    }

    pub(crate) fn movement_source(&self) -> Option<&MovementSource> {
        self.movement.source.as_deref()
    }

    pub(crate) fn move_decision(&self) -> Option<&ReferenceMoveDecision> {
        self.movement.decision.as_ref()
    }

    /// The kind of move a publication from this head makes.
    pub(crate) fn publication_kind(&self) -> ReferenceMoveKind {
        if self.movement.source.is_some() {
            // A patch brings in another commit's change under the same rules.
            ReferenceMoveKind::Merge
        } else {
            ReferenceMoveKind::Write
        }
    }
}

use worth_execution::report::Disposition::{CorrectInput, Reauthorize};

crate::denial_report::world_denial_report!(ProductBranchMergeDenial, "branch_merge", {
    Self::ForeignOwner => (
        "foreign_owner",
        "The merged head belongs to another World.",
        (Authorization, Reauthorize)
    ),
    Self::SameCommit => (
        "same_commit",
        "The two heads already select one commit.",
        (InvalidInput, CorrectInput)
    ),
});

/// A reviewed merge can select only the commit named by its move decision.
pub(crate) fn selects_reviewed_merge(
    decision: &worth_proof::ReferenceMoveDecision,
    commit: u64,
) -> bool {
    use worth_proof::ReferenceMoveKind;
    let bytes: [u8; 8] = commit.to_le_bytes();
    let mut digest = worth_foundational::Sha256Digest::default();
    digest.update(&(bytes.len() as u64).to_le_bytes());
    digest.update(&bytes);
    decision.scope.move_kind == ReferenceMoveKind::Merge
        && decision.abilities.bound_review
        && decision.draft_digest == digest.finish()
}
