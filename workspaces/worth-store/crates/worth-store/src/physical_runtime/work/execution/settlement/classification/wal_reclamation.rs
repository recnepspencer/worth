use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::MediaOperationRole;

use crate::physical_runtime::work::{
    CompletedPhysicalWalReclamationAction, DispatchedPhysicalWork,
    IndeterminatePhysicalWalReclamationAction, PhysicalWorkCompletionPosture,
    PhysicalWorkEffectFate, PhysicalWorkPublicationResiduePosture, PhysicalWorkRecoveryDisposition,
    PhysicalWorkRecoveryTarget, PhysicalWorkSettlementEvidence, PhysicalWorkTerminalCause,
    PhysicalWorkTerminalFailure,
};

pub(super) fn matches_completed(
    dispatched: &DispatchedPhysicalWork,
    physical: &CompletedPhysicalWalReclamationAction,
) -> bool {
    dispatched
        .intent()
        .scope()
        .wal_reclamation_target()
        .is_some_and(|scope| {
            scope.checkpoint() == physical.checkpoint()
                && scope.segment() == physical.segment()
                && scope.lsn_range() == physical.lsn_range()
                && scope.byte_count() == physical.byte_count()
        })
}

pub(super) fn matches_indeterminate(
    dispatched: &DispatchedPhysicalWork,
    physical: &IndeterminatePhysicalWalReclamationAction,
) -> bool {
    dispatched
        .intent()
        .scope()
        .wal_reclamation_target()
        .is_some_and(|scope| {
            scope.checkpoint() == physical.checkpoint() && scope.segment() == physical.segment()
        })
}

pub(super) fn classify_completed(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedPhysicalWalReclamationAction,
    completion: PhysicalDispatchCompletion,
) -> PhysicalWorkSettlementEvidence {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        return PhysicalWorkSettlementEvidence::WalReclamation {
            physical,
            completion,
        };
    }
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::WrittenButCompletionContradicted,
        target: recovery_target(dispatched),
        completed_bytes: 0,
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::Delete,
        completion: PhysicalWorkCompletionPosture::Contradicted,
        publication_residue: PhysicalWorkPublicationResiduePosture::DeletionMayHaveOccurred,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::CompletionContradictedAfterEffect,
    })
}

pub(super) fn classify_indeterminate(
    dispatched: &DispatchedPhysicalWork,
    physical: IndeterminatePhysicalWalReclamationAction,
) -> PhysicalWorkSettlementEvidence {
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::Indeterminate,
        target: recovery_target(dispatched),
        completed_bytes: 0,
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::Delete,
        completion: PhysicalWorkCompletionPosture::NotObserved,
        publication_residue: PhysicalWorkPublicationResiduePosture::DeletionMayHaveOccurred,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::Backend(physical.failure()),
    })
}

fn recovery_target(dispatched: &DispatchedPhysicalWork) -> PhysicalWorkRecoveryTarget {
    let scope = dispatched
        .intent()
        .scope()
        .wal_reclamation_target()
        .expect("WAL reclamation work carries exact scope");
    PhysicalWorkRecoveryTarget::WalSegmentReclamation {
        segment: scope.segment().segment().get(),
        generation: scope.segment().generation().get(),
    }
}
