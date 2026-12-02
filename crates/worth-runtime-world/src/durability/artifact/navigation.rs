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
}

impl WorldNavigationRecord {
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
            || self.principal.as_ref().is_some_and(|principal| {
                !self.movement.is_some_and(|decision| {
                    decision.principal == principal.digest() && decision.abilities.merge
                })
            })
            || self.movement.is_some_and(|decision| {
                !super::movement::decides(
                    &decision,
                    ReferenceMoveKind::Navigate,
                    expected.incarnation.ordinal(),
                    expected.generation.get(),
                )
            })
        {
            return Err(WorldDurableFrameDenial::IdentityMismatch);
        }
        Ok(())
    }
}
