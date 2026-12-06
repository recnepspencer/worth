use std::sync::{Arc, Weak};

use super::{PhysicalEffectActivity, PhysicalSubmissionState};

pub(in crate::physical_runtime::work) struct PhysicalWorkCapacityLease {
    state: Weak<PhysicalSubmissionState>,
    identity: super::PhysicalWorkIdentity,
    release: Arc<super::super::command_storage::PhysicalCommandRelease>,
}

impl PhysicalWorkCapacityLease {
    pub(super) fn new(
        state: &Arc<PhysicalSubmissionState>,
        identity: super::PhysicalWorkIdentity,
        release: Arc<super::super::command_storage::PhysicalCommandRelease>,
    ) -> Self {
        Self {
            state: Arc::downgrade(state),
            identity,
            release,
        }
    }

    pub(in crate::physical_runtime::work) fn mark_stage(
        &self,
        stage: crate::physical_runtime::PhysicalWorkTerminalStage,
    ) {
        if let Some(state) = self.state.upgrade() {
            state.commands.mark_stage(self.identity, stage);
        }
    }

    pub(in crate::physical_runtime::work) fn begin_dispatch(
        &self,
    ) -> Option<PhysicalEffectActivity> {
        self.state
            .upgrade()
            .and_then(|state| state.begin_effect(self.identity))
    }

    pub(in crate::physical_runtime::work) fn mark_pressure(
        &self,
        pressure: crate::physical_runtime::PhysicalWorkPressureClass,
    ) -> Result<(), crate::physical_runtime::PhysicalWorkPreEffectDenial> {
        let Some(state) = self.state.upgrade() else {
            return Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::AdmissionStopped);
        };
        if state.commands.mark_pressure(self.identity, pressure) {
            return Ok(());
        }
        if self.release.is_cancelled() {
            return Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::ConsumerCancelled);
        }
        if !state.accepts_work() {
            return Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::AdmissionStopped);
        }
        Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::CommandAbsent)
    }

    pub(in crate::physical_runtime::work) fn require_consumer_active(
        &self,
    ) -> Result<(), crate::physical_runtime::PhysicalWorkPreEffectDenial> {
        if self.release.is_cancelled() {
            return Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::ConsumerCancelled);
        }
        Ok(())
    }

    pub(in crate::physical_runtime::work) fn bind_ticket(
        &self,
        ticket: crate::physical_runtime::PhysicalWorkTicket,
        route: crate::physical_runtime::PhysicalSignalAspectBindingDigest,
    ) -> bool {
        self.state
            .upgrade()
            .is_some_and(|state| state.commands.bind_ticket(self.identity, ticket, route))
    }

    pub(in crate::physical_runtime::work) fn release_settled(
        &self,
        fate: crate::physical_runtime::PhysicalWorkEffectFate,
        recovery: crate::physical_runtime::PhysicalWorkRecoveryDisposition,
    ) {
        if !self.release.claim_release() {
            return;
        }
        let Some(state) = self.state.upgrade() else {
            return;
        };
        if let Some(released) = state.commands.release(self.identity) {
            state.release_capacity(released.scope_members, released.semantic_bytes);
            state
                .accounting
                .record_terminal(released.operation, released.pressure);
            state
                .terminal_ledger
                .record(super::super::PhysicalWorkTerminalEvent::Settled {
                    identity: self.identity,
                    fate,
                    recovery,
                    consumer_cancelled: released.consumer_cancelled,
                });
        }
    }

    pub(in crate::physical_runtime::work) fn is_cancelled(&self) -> bool {
        self.release.is_cancelled()
    }
}

impl Drop for PhysicalWorkCapacityLease {
    fn drop(&mut self) {
        let Some(state) = self.state.upgrade() else {
            return;
        };
        // Readiness is synchronous and owns nothing to join, so an
        // abandoned command releases its capacity on the dropping thread.
        if self.release.claim_release() {
            state.release_abandoned(self.identity);
        }
    }
}
