//! What an original open records about the movement it was admitted for.
use super::{WorldDurableFrameDenial, WorldOpenAttemptRecord};
use crate::history::dag::successor_generation;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

/// The second parent of a merge, with the generation recovery checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WorldMergeSource {
    pub(crate) commit: DurableCompositeCommitIdentity,
    pub(crate) commit_generation: u64,
}

impl WorldOpenAttemptRecord {
    pub(crate) const fn move_kind(&self) -> ReferenceMoveKind {
        match self.merge {
            Some(_) => ReferenceMoveKind::Merge,
            None => ReferenceMoveKind::Write,
        }
    }

    /// The generation follows from the parents, and the decision was made for
    /// this reference, revision and kind of move.
    pub(in crate::durability) fn validate_description(
        &self,
    ) -> Result<(), WorldDurableFrameDenial> {
        let generation = successor_generation(
            self.expected.commit_generation,
            self.merge.map(|source| source.commit_generation),
        );
        let merges_itself = self
            .merge
            .is_some_and(|source| source.commit == self.expected.commit);
        if generation != Some(self.commit_generation)
            || merges_itself
            || self.movement.is_some_and(|decision| {
                !decides(
                    &decision,
                    self.move_kind(),
                    self.expected.incarnation.ordinal(),
                    self.expected.generation.get(),
                )
            })
        {
            return Err(WorldDurableFrameDenial::IdentityMismatch);
        }
        Ok(())
    }
}

pub(in crate::durability) fn decides(
    decision: &ReferenceMoveDecision,
    kind: ReferenceMoveKind,
    ref_incarnation: u64,
    revision: u64,
) -> bool {
    decision.scope.move_kind == kind
        && decision.scope.ref_incarnation == ref_incarnation
        && decision.scope.expected_revision == revision
}
