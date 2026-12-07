//! The one boundary every media operation crosses: it keeps the owner's
//! production counters and consults the certification fault interposer, which
//! ordinary builds compile to a zero-sized no-op.
use std::sync::Arc;

use super::{
    fault_interposition::{MediaFaultAttempt, MediaFaultInterposer},
    fault_schedule::MediaFaultSchedule,
    operation_counters::MediaCounterCells,
    MediaCounterTerminal, MediaOperationRole,
};

#[derive(Debug)]
pub(super) struct MediaOperationBoundary {
    faults: MediaFaultInterposer,
    counters: Arc<MediaCounterCells>,
}

impl MediaOperationBoundary {
    pub(super) fn new(schedule: MediaFaultSchedule, counters: Arc<MediaCounterCells>) -> Self {
        Self {
            faults: MediaFaultInterposer::new(schedule),
            counters,
        }
    }

    /// Whether any fault or pause rule is installed for this owner's lifetime.
    pub(super) fn schedules_faults(&self) -> bool {
        self.faults.schedules_faults()
    }

    pub(super) fn begin(
        &self,
        role: MediaOperationRole,
        requested_bytes: u64,
    ) -> MediaBoundaryAttempt<'_> {
        self.begin_operation(
            role,
            requested_bytes,
            super::MediaOperationCoordinates::unbound(),
        )
    }

    pub(super) fn begin_operation(
        &self,
        role: MediaOperationRole,
        requested_bytes: u64,
        coordinates: super::MediaOperationCoordinates,
    ) -> MediaBoundaryAttempt<'_> {
        self.counters.begin(role, requested_bytes);
        if coordinates.operation_identity().is_some() {
            self.counters.identified_operation(role);
        }
        MediaBoundaryAttempt {
            boundary: self,
            role,
            fault: self
                .faults
                .attempt(role, requested_bytes, coordinates, &self.counters),
            terminal: false,
        }
    }

    pub(super) fn bind_runtime_incarnation(&self, runtime_incarnation: u64) {
        self.faults.bind_runtime_incarnation(runtime_incarnation);
    }

    pub(super) fn bind_owner(&self, owner: super::MediaOwnerIdentity) {
        self.faults.bind_owner(owner);
    }

    pub(super) fn bind_store(
        &self,
        store: worth_store_physical_format::store_namespace::StableStoreIdentity,
    ) {
        self.faults.bind_store(store);
    }

    pub(super) fn counters(&self) -> &MediaCounterCells {
        &self.counters
    }

    pub(super) fn shared_counters(&self) -> &Arc<MediaCounterCells> {
        &self.counters
    }

    pub(super) fn begin_lease_release(&self) -> MediaBoundaryAttempt<'_> {
        let attempt = self.begin(MediaOperationRole::ReleaseMutationLease, 0);
        self.faults.pause_before_lease_release(&attempt.fault);
        attempt
    }
}

/// One counted operation. Exactly one terminal is recorded: a settling method,
/// or an indeterminate effect when the attempt is dropped unsettled.
pub(super) struct MediaBoundaryAttempt<'boundary> {
    boundary: &'boundary MediaOperationBoundary,
    role: MediaOperationRole,
    fault: MediaFaultAttempt,
    terminal: bool,
}

impl MediaBoundaryAttempt<'_> {
    pub(super) fn fail_before_error(&self) -> Option<std::io::Error> {
        self.fault.fail_before_error()
    }

    pub(super) fn barrier_error(&self) -> Option<std::io::Error> {
        self.fault.barrier_error()
    }

    pub(super) fn transfer_limit(&self, requested: u64) -> u64 {
        self.fault.transfer_limit(requested)
    }

    pub(super) fn effect_observation_is_indeterminate(&self) -> bool {
        self.fault.effect_observation_is_indeterminate()
    }

    pub(super) fn completed(mut self, completed_bytes: u64) {
        self.settle(MediaCounterTerminal::Completed, completed_bytes);
        self.counters().completed(self.role, completed_bytes);
    }

    pub(super) fn denied(mut self) {
        self.settle(MediaCounterTerminal::DeniedBeforeEffect, 0);
        self.counters().denied(self.role);
    }

    pub(super) fn confinement_denied(mut self) {
        self.settle(MediaCounterTerminal::DeniedBeforeEffect, 0);
        self.counters().confinement_denied(self.role);
    }

    pub(super) fn stale_handle_denied(mut self) {
        self.settle(MediaCounterTerminal::DeniedBeforeEffect, 0);
        self.counters().stale_handle_denied(self.role);
    }

    pub(super) fn unsupported_capability(mut self) {
        self.settle(MediaCounterTerminal::DeniedBeforeEffect, 0);
        self.counters().unsupported_capability(self.role);
    }

    pub(super) fn partial(mut self, completed_bytes: u64) {
        self.settle(MediaCounterTerminal::PartialEffect, completed_bytes);
        self.counters().partial(self.role, completed_bytes);
    }

    pub(super) fn indeterminate(mut self, completed_bytes: u64) {
        self.settle(MediaCounterTerminal::IndeterminateEffect, completed_bytes);
        self.counters().indeterminate(self.role, completed_bytes);
    }

    /// A certification panic or pause after the effect happens before the
    /// terminal is recorded, so a panic leaves the drop path to count it.
    fn settle(&mut self, terminal: MediaCounterTerminal, completed_bytes: u64) {
        self.fault.after_boundary();
        self.fault
            .record_terminal(&self.boundary.counters, terminal, completed_bytes);
        self.terminal = true;
    }

    fn counters(&self) -> &MediaCounterCells {
        &self.boundary.counters
    }
}

impl Drop for MediaBoundaryAttempt<'_> {
    fn drop(&mut self) {
        if !self.terminal {
            self.fault.record_terminal(
                &self.boundary.counters,
                MediaCounterTerminal::IndeterminateEffect,
                0,
            );
            self.counters().indeterminate(self.role, 0);
        }
    }
}
