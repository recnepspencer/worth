//! What a publication does to the reference it moves, beyond its own change.
use super::ProductBranchObservation;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

/// Bound to the expected head it moves, so the two cannot be mixed.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProductBranchMovement {
    /// The commit merged in. The retained observation keeps it until then.
    merge_source: Option<Box<ProductBranchObservation>>,
    decision: Option<ReferenceMoveDecision>,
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
    pub fn merging(mut self, source: Self) -> Result<Self, ProductBranchMergeDenial> {
        if source.owner_identity() != self.owner_identity() {
            return Err(ProductBranchMergeDenial::ForeignOwner);
        }
        if source.selected_commit() == self.selected_commit() {
            return Err(ProductBranchMergeDenial::SameCommit);
        }
        self.movement.merge_source = Some(Box::new(source));
        Ok(self)
    }

    /// Bind a decision World has admitted for a move of this exact head.
    pub(crate) fn with_decision(mut self, decision: ReferenceMoveDecision) -> Self {
        self.movement.decision = Some(decision);
        self
    }

    pub(crate) fn merge_source(&self) -> Option<&ProductBranchObservation> {
        self.movement.merge_source.as_deref()
    }

    pub(crate) fn move_decision(&self) -> Option<&ReferenceMoveDecision> {
        self.movement.decision.as_ref()
    }

    /// The kind of move a publication from this head makes.
    pub(crate) fn publication_kind(&self) -> ReferenceMoveKind {
        if self.movement.merge_source.is_some() {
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
