use worth_store_physical_backend::BackendQueueExecutionPlanBinding;

use super::DispatchedPhysicalWork;
use crate::physical_runtime::work::{
    PhysicalWorkEffectClass, PhysicalWorkEffectFate, PhysicalWorkRecoveryDisposition,
    PhysicalWorkSettlementEvidence, PhysicalWorkTerminalStage,
};

pub struct SettledPhysicalWork {
    dispatched: DispatchedPhysicalWork,
    evidence: PhysicalWorkSettlementEvidence,
    recovery: PhysicalWorkRecoveryDisposition,
    recovery_obligation: crate::physical_runtime::PhysicalEffectRecoveryObligation,
}

impl SettledPhysicalWork {
    pub const fn intent(&self) -> &crate::physical_runtime::work::PhysicalWorkIntent {
        self.dispatched.intent()
    }

    pub const fn evidence(&self) -> &PhysicalWorkSettlementEvidence {
        &self.evidence
    }

    /// What the settlement left in the recovery journal. A retained effect
    /// whose recovery record could not be written reports
    /// `RetainedWithoutRecord` alongside its failed evidence.
    pub const fn recovery_obligation(
        &self,
    ) -> crate::physical_runtime::PhysicalEffectRecoveryObligation {
        self.recovery_obligation
    }

    pub(in crate::physical_runtime) fn into_evidence(self) -> PhysicalWorkSettlementEvidence {
        self.evidence
    }

    pub fn effect_identity(&self) -> Option<crate::physical_runtime::PhysicalEffectIdentity> {
        let backend = match &self.evidence {
            PhysicalWorkSettlementEvidence::Inspection { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::InspectionDenied(_) => return None,
            PhysicalWorkSettlementEvidence::Metadata { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::Read { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::Write { physical, .. }
            | PhysicalWorkSettlementEvidence::Publication { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::NewArtifact { physical, .. } => {
                physical.write_operation()
            }
            #[cfg(feature = "recovery-runtime-owner")]
            PhysicalWorkSettlementEvidence::RecoveryStaging { physical, .. } => {
                if let Some(created) = physical.created() {
                    created.write_operation()
                } else if let Some(appended) = physical.appended() {
                    appended.operation()
                } else {
                    physical.verified()?.operation()
                }
            }
            PhysicalWorkSettlementEvidence::PublicationEffect { physical, .. } => {
                physical.physical().operation()
            }
            PhysicalWorkSettlementEvidence::WalAppend { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::WalSegmentCreate { physical, .. } => {
                physical.write_operation()
            }
            PhysicalWorkSettlementEvidence::WalBarrier { physical, .. } => {
                physical.physical().operation()
            }
            PhysicalWorkSettlementEvidence::Checkpoint { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::WalReclamation { physical, .. } => physical.operation(),
            PhysicalWorkSettlementEvidence::TerminalFailure(failure) => failure.backend_operation(),
            PhysicalWorkSettlementEvidence::NoEffect(_)
            | PhysicalWorkSettlementEvidence::StaleOrForeign => return None,
        };
        Some(crate::physical_runtime::PhysicalEffectIdentity::new(
            self.intent().identity(),
            backend,
        ))
    }

    pub const fn authority(&self) -> &crate::physical_runtime::AdmittedPhysicalWorkAuthority {
        self.dispatched.authority()
    }

    pub const fn ticket(&self) -> super::super::PhysicalWorkTicket {
        self.dispatched.ticket()
    }

    pub const fn scheduler_binding(&self) -> BackendQueueExecutionPlanBinding {
        self.dispatched.scheduler_binding()
    }

    pub const fn recovery_disposition(&self) -> PhysicalWorkRecoveryDisposition {
        self.recovery
    }

    pub(in crate::physical_runtime) fn retry_is_physically_safe(&self) -> bool {
        if self.evidence.fate() != PhysicalWorkEffectFate::ProvenNoEffect
            || self.recovery != self.intent().recovery()
        {
            return false;
        }
        matches!(
            (self.intent().effect(), self.intent().recovery()),
            (
                PhysicalWorkEffectClass::ReadOnly,
                PhysicalWorkRecoveryDisposition::NoEffect,
            ) | (
                PhysicalWorkEffectClass::IdempotentExactWrite,
                PhysicalWorkRecoveryDisposition::RetryExact,
            )
        )
    }

    pub(in crate::physical_runtime) fn from_settlement(
        mut dispatched: DispatchedPhysicalWork,
        evidence: PhysicalWorkSettlementEvidence,
        recovery_obligation: crate::physical_runtime::PhysicalEffectRecoveryObligation,
    ) -> Self {
        dispatched.release_scheduler_capacity();
        dispatched
            .admitted
            .mark_stage(PhysicalWorkTerminalStage::Settling);
        let recovery = if recovery_obligation.is_retained() {
            PhysicalWorkRecoveryDisposition::InspectionRequired
        } else {
            evidence.recovery_disposition(dispatched.intent().recovery())
        };
        dispatched
            .admitted
            .release_settled(evidence.fate(), recovery);
        Self {
            dispatched,
            evidence,
            recovery,
            recovery_obligation,
        }
    }
}
