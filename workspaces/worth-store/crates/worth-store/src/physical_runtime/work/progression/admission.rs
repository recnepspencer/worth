use super::super::submission::{PhysicalEffectActivity, PhysicalWorkCapacityLease};
use super::super::{
    AdmittedPhysicalWorkAuthority, PhysicalWorkIntent, PhysicalWorkPressureClass,
    PhysicalWorkRecoveryDisposition, PhysicalWorkTerminalStage,
};

pub struct AdmittedPhysicalWork {
    intent: PhysicalWorkIntent,
    authority: AdmittedPhysicalWorkAuthority,
    capacity: PhysicalWorkCapacityLease,
}

impl AdmittedPhysicalWork {
    pub(in crate::physical_runtime::work) fn new(
        intent: PhysicalWorkIntent,
        authority: AdmittedPhysicalWorkAuthority,
        capacity: PhysicalWorkCapacityLease,
    ) -> Self {
        Self {
            intent,
            authority,
            capacity,
        }
    }

    pub const fn intent(&self) -> &PhysicalWorkIntent {
        &self.intent
    }

    pub const fn authority(&self) -> &AdmittedPhysicalWorkAuthority {
        &self.authority
    }

    pub(super) fn mark_stage(&self, stage: PhysicalWorkTerminalStage) {
        self.capacity.mark_stage(stage);
    }

    pub(super) fn bind_ticket(
        &self,
        ticket: super::PhysicalWorkTicket,
        route: super::super::PhysicalSignalAspectBindingDigest,
    ) -> bool {
        self.capacity.bind_ticket(ticket, route)
    }

    pub(super) fn release_settled(
        &self,
        fate: super::super::PhysicalWorkEffectFate,
        recovery: PhysicalWorkRecoveryDisposition,
    ) {
        self.capacity.release_settled(fate, recovery);
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.capacity.is_cancelled()
    }

    pub(super) fn begin_dispatch(&self) -> Option<PhysicalEffectActivity> {
        self.capacity.begin_dispatch()
    }

    pub(super) fn admit_scheduler_pressure(
        &self,
        pressure: PhysicalWorkPressureClass,
    ) -> Result<(), super::super::PhysicalWorkPreEffectDenial> {
        self.capacity.mark_pressure(pressure)
    }

    pub(super) fn require_consumer_active(
        &self,
    ) -> Result<(), super::super::PhysicalWorkPreEffectDenial> {
        self.capacity.require_consumer_active()
    }
}
