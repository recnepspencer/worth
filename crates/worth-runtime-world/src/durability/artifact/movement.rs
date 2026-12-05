//! What an original open records about the movement it was admitted for.
use super::{WorldDurableFrameDenial, WorldOpenAttemptRecord};
use crate::history::PatchDirection;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};
use worth_runtime_world_history_dag::facade::successor_generation;
use worth_runtime_world_history_dag::facade::CommitParentEdge;

/// The commit beside the mainline a movement draws on, with the generation
/// recovery checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WorldMovementSource {
    pub(crate) commit: DurableCompositeCommitIdentity,
    pub(crate) commit_generation: u64,
    pub(crate) role: WorldMovementRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorldMovementRole {
    /// The second parent of a merge.
    Merged,
    /// The commit whose change against `parent` is applied or compensated. It
    /// is no parent of the commit that uses it.
    Patched {
        parent: DurableCompositeCommitIdentity,
        edge: CommitParentEdge,
        direction: PatchDirection,
    },
}

impl WorldMovementSource {
    fn merged(&self) -> Option<&Self> {
        match self.role {
            WorldMovementRole::Merged => Some(self),
            WorldMovementRole::Patched { .. } => None,
        }
    }

    /// Every recorded commit the movement keeps retained.
    pub(crate) fn kept(&self) -> impl Iterator<Item = DurableCompositeCommitIdentity> {
        let parent = match self.role {
            WorldMovementRole::Merged => None,
            WorldMovementRole::Patched { parent, .. } => Some(parent),
        };
        [self.commit].into_iter().chain(parent)
    }
}

impl WorldOpenAttemptRecord {
    pub(crate) const fn move_kind(&self) -> ReferenceMoveKind {
        match self.source {
            // A patch brings in another commit's change under the same rules.
            Some(_) => ReferenceMoveKind::Merge,
            None => ReferenceMoveKind::Write,
        }
    }

    /// The generation follows from the parents, and the decision was made for
    /// this reference, revision and kind of move.
    pub(in crate::durability) fn validate_description(
        &self,
    ) -> Result<(), WorldDurableFrameDenial> {
        let merged = self.source.as_ref().and_then(WorldMovementSource::merged);
        let generation = successor_generation(
            self.expected.commit_generation,
            merged.map(|source| source.commit_generation),
        );
        let merges_itself = merged.is_some_and(|source| source.commit == self.expected.commit);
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
