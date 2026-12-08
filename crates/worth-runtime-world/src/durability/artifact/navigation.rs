//! What a workspace step records: one reference moving, authoring no commit,
//! from its head to another commit its history already retains.
//!
//! The record is durable before any component moves. Readmission installs the
//! selected commit at exactly the next generation of the same reference; a
//! component that had not yet moved when the process stopped is moved then.
use super::{DurableWorldHead, WorldDurableFrameDenial};
use worth_foundational::facade::HomeIncarnation;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorldNavigationRecord {
    pub(crate) expected: DurableWorldHead,
    pub(crate) selected: DurableWorldHead,
    pub(crate) publishing_incarnation: HomeIncarnation,
    /// The decision the step was admitted under. Recovery replays it.
    pub(crate) movement: Option<ReferenceMoveDecision>,
    pub(crate) principal: Option<crate::lifecycle::ProductNavigationPrincipal>,
    pub(crate) group_label: Option<std::sync::Arc<str>>,
}

impl WorldNavigationRecord {
    pub(crate) fn move_kind(&self) -> ReferenceMoveKind {
        if self
            .movement
            .is_some_and(|decision| decision.scope.move_kind == ReferenceMoveKind::Merge)
        {
            ReferenceMoveKind::Merge
        } else {
            ReferenceMoveKind::Navigate
        }
    }

    /// The same reference at exactly its next generation, selecting another
    /// commit, under a decision made for this reference, revision and kind.
    pub(in crate::durability) fn validate_description(
        &self,
    ) -> Result<(), WorldDurableFrameDenial> {
        let (expected, selected) = (&self.expected, &self.selected);
        let next = expected.generation.get().checked_add(1);
        if selected.branch != expected.branch
            || selected.incarnation != expected.incarnation
            || Some(selected.generation.get()) != next
            || selected.commit == expected.commit
            || self.group_label.as_ref().is_some_and(|label| {
                selected.commit.ordinal() <= expected.commit.ordinal()
                    || !crate::lifecycle::workspace_metadata::group_label_is_valid(label)
                    || !self.movement.is_some_and(|decision| {
                        crate::lifecycle::workspace_metadata::selects_workspace_gesture(
                            &decision,
                            selected.commit.ordinal(),
                            label,
                        )
                    })
            })
            || self.principal.as_ref().is_some_and(|principal| {
                !self.movement.is_some_and(|decision| {
                    decision.principal == principal.digest() && decision.abilities.merge
                })
            })
            || self.movement.is_some_and(|decision| {
                !super::movement::decides(
                    &decision,
                    self.move_kind(),
                    expected.incarnation.ordinal(),
                    expected.generation.get(),
                )
            })
            || (self.move_kind() == ReferenceMoveKind::Merge
                && (self.principal.is_some()
                    || !self.movement.is_some_and(|decision| {
                        crate::branch::selects_reviewed_merge(&decision, selected.commit.ordinal())
                    })))
        {
            return Err(WorldDurableFrameDenial::IdentityMismatch);
        }
        Ok(())
    }
}
