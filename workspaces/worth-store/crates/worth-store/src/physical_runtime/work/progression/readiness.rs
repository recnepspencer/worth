use super::{AdmittedPhysicalWork, PhysicalWorkReadinessEvidence, PhysicalWorkTicket};
use crate::physical_runtime::work::{
    AdmittedPhysicalWorkAuthority, PhysicalWorkIntent, PhysicalWorkPressureClass,
};

/// Admitted work its runtime granted readiness. Readiness is synchronous:
/// the grant is immediate and every later wait happens in the blocking
/// executor, never here.
pub struct ReadyPhysicalWork {
    pub(super) admitted: AdmittedPhysicalWork,
    pub(super) readiness: PhysicalWorkReadinessEvidence,
}

impl ReadyPhysicalWork {
    pub(in crate::physical_runtime) fn new(
        admitted: AdmittedPhysicalWork,
        readiness: PhysicalWorkReadinessEvidence,
    ) -> Self {
        admitted.mark_stage(super::super::PhysicalWorkTerminalStage::Ready);
        let bound = admitted.bind_ticket(readiness.ticket, admitted.authority().binding());
        debug_assert!(bound);
        Self {
            admitted,
            readiness,
        }
    }

    pub const fn intent(&self) -> &PhysicalWorkIntent {
        self.admitted.intent()
    }

    pub const fn authority(&self) -> &AdmittedPhysicalWorkAuthority {
        self.admitted.authority()
    }

    pub const fn ticket(&self) -> PhysicalWorkTicket {
        self.readiness.ticket
    }

    pub fn consumer_handle(&self) -> super::super::PhysicalWorkConsumerHandle {
        super::super::PhysicalWorkConsumerHandle::new(
            self.intent().identity(),
            self.readiness.ticket,
            self.authority().binding(),
        )
    }

    pub(in crate::physical_runtime::work) fn admit_scheduler_pressure(
        &self,
        pressure: PhysicalWorkPressureClass,
    ) -> Result<(), super::super::PhysicalWorkPreEffectDenial> {
        self.admitted.admit_scheduler_pressure(pressure)
    }

    pub(in crate::physical_runtime) fn require_consumer_active(
        &self,
    ) -> Result<(), super::super::PhysicalWorkPreEffectDenial> {
        self.admitted.require_consumer_active()
    }
}
