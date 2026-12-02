//! An attempt whose open, Relational commit and occurrence share one WAL
//! member: the staged open's acknowledgement, its pre-effect withdrawal, and
//! the occurrence lent to the commit's follower and returned after it.
use super::ActiveAttemptCustody;
use crate::branch::WorldProductMovementPermit;
use crate::durability::{
    WorldDurableOpenCustody, WorldDurablePublicationStop, WorldOccurrenceCustody,
    WorldRelationalEvidence,
};
use std::sync::Arc;

impl ActiveAttemptCustody {
    /// The submitted open the medium staged and has not acknowledged.
    pub(crate) fn staged_open(&self) -> Option<Arc<WorldDurableOpenCustody>> {
        self.record
            .state()
            .resources
            .as_ref()?
            .durable_open
            .clone()
            .filter(|open| open.awaiting_acknowledgement())
    }

    /// Takes the staged open's real receipt: the WAL member that carried it
    /// has completed, or observing it now publishes what is staged.
    pub(crate) fn acknowledge_staged_open(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorldDurablePublicationStop> {
        let Some(open) = self.staged_open() else {
            return Ok(());
        };
        let committed = open.binding.publish(&open.subject, execution)?;
        open.acknowledge(committed.into_witness());
        Ok(())
    }

    /// Withdraws a staged open no WAL member carried, so a pre-effect refusal
    /// leaves nothing durable. `false` keeps the open as it was.
    pub(crate) fn withdraw_staged_open(&mut self) -> bool {
        let Some(open) = self.staged_open() else {
            return false;
        };
        if !open.binding.withdraw_staged(&open.subject) {
            return false;
        }
        self.retain_durable_open(None);
        true
    }

    /// Lends the prepared occurrence to the canonical commit's follower.
    pub(crate) fn lend_occurrence(&mut self) -> Option<WorldOccurrenceCustody> {
        self.lease_resources()
            .resources_mut()
            .durable_occurrence
            .take()
    }

    /// Returns the lent occurrence with the movement its follower admitted and
    /// the evidence of the commit it became durable with.
    pub(crate) fn return_occurrence(
        &mut self,
        occurrence: Option<WorldOccurrenceCustody>,
        movement: Option<WorldProductMovementPermit>,
        bundled: Option<WorldRelationalEvidence>,
    ) {
        let mut lease = self.lease_resources();
        let resources = lease.resources_mut();
        resources.durable_occurrence = occurrence;
        if movement.is_some() {
            resources.durable_movement = movement;
        }
        resources.bundled_occurrence = bundled;
    }

    /// The evidence of a commit the occurrence is already durable with.
    pub(crate) fn take_bundled_occurrence(&mut self) -> Option<WorldRelationalEvidence> {
        self.lease_resources()
            .resources_mut()
            .bundled_occurrence
            .take()
    }
}
