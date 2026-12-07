use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::{
    CompletedArtifactAppend, CompletedArtifactNewWrite, IndeterminateArtifactAppend,
    IndeterminateArtifactNewWrite, MediaOperationRole,
};

pub(super) fn classify_completed_wal_append(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedArtifactAppend,
    completion: PhysicalDispatchCompletion,
) -> PhysicalWorkSettlementEvidence {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        return PhysicalWorkSettlementEvidence::WalAppend {
            physical,
            completion,
        };
    }
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::WrittenButCompletionContradicted,
        target: wal_append_recovery_target(dispatched),
        completed_bytes: physical.range().byte_count(),
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::PositionedWrite,
        completion: PhysicalWorkCompletionPosture::Contradicted,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::CompletionContradictedAfterEffect,
    })
}

pub(super) fn indeterminate_wal_append(
    dispatched: &DispatchedPhysicalWork,
    physical: IndeterminateArtifactAppend,
) -> PhysicalWorkSettlementEvidence {
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::Indeterminate,
        target: wal_append_recovery_target(dispatched),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::PositionedWrite,
        completion: PhysicalWorkCompletionPosture::NotObserved,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::Backend(physical.failure()),
    })
}

pub(super) fn classify_completed_wal_barrier(
    dispatched: &DispatchedPhysicalWork,
    physical: crate::physical_runtime::work::CompletedPhysicalWalBarrier,
    completion: PhysicalDispatchCompletion,
) -> PhysicalWorkSettlementEvidence {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        return PhysicalWorkSettlementEvidence::WalBarrier {
            physical,
            completion,
        };
    }
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::WrittenButCompletionContradicted,
        target: wal_barrier_recovery_target(dispatched),
        completed_bytes: 0,
        backend_operation: physical.physical().operation(),
        backend_role: MediaOperationRole::SynchronizeFileState,
        completion: PhysicalWorkCompletionPosture::Contradicted,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::CompletionContradictedAfterEffect,
    })
}

pub(super) fn indeterminate_wal_barrier(
    dispatched: &DispatchedPhysicalWork,
    physical: crate::physical_runtime::work::IndeterminatePhysicalWalBarrier,
) -> PhysicalWorkSettlementEvidence {
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::Indeterminate,
        target: wal_barrier_recovery_target(dispatched),
        completed_bytes: 0,
        backend_operation: physical.physical().operation(),
        backend_role: MediaOperationRole::SynchronizeFileState,
        completion: PhysicalWorkCompletionPosture::NotObserved,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::Backend(physical.physical().failure()),
    })
}

fn wal_append_recovery_target(dispatched: &DispatchedPhysicalWork) -> PhysicalWorkRecoveryTarget {
    let scope = dispatched
        .intent()
        .scope()
        .wal_append_target()
        .expect("WAL append work carries WAL scope");
    PhysicalWorkRecoveryTarget::WalArtifactInterval {
        segment: scope.segment(),
        generation: scope.generation(),
        offset: scope.offset(),
        byte_count: scope.byte_count(),
    }
}

fn wal_barrier_recovery_target(dispatched: &DispatchedPhysicalWork) -> PhysicalWorkRecoveryTarget {
    let scope = dispatched
        .intent()
        .scope()
        .wal_barrier_target()
        .expect("WAL barrier work carries WAL barrier scope");
    PhysicalWorkRecoveryTarget::WalArtifactInterval {
        segment: scope.segment(),
        generation: scope.generation(),
        offset: scope.append_offset(),
        byte_count: scope.append_byte_count(),
    }
}

use crate::physical_runtime::{
    DispatchedPhysicalWork, PhysicalWorkCompletionPosture, PhysicalWorkEffectFate,
    PhysicalWorkPublicationResiduePosture, PhysicalWorkRecoveryDisposition,
    PhysicalWorkRecoveryTarget, PhysicalWorkSettlementEvidence, PhysicalWorkTerminalCause,
    PhysicalWorkTerminalFailure,
};

pub(super) fn classify_completed_wal_segment_create(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedArtifactNewWrite,
    completion: PhysicalDispatchCompletion,
) -> PhysicalWorkSettlementEvidence {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        return PhysicalWorkSettlementEvidence::WalSegmentCreate {
            physical,
            completion,
        };
    }
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::WrittenButCompletionContradicted,
        target: recovery_target(dispatched),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical.write_operation(),
        backend_role: MediaOperationRole::PositionedWrite,
        completion: PhysicalWorkCompletionPosture::Contradicted,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::CompletionContradictedAfterEffect,
    })
}

pub(super) fn indeterminate_wal_segment_create(
    dispatched: &DispatchedPhysicalWork,
    physical: IndeterminateArtifactNewWrite,
) -> PhysicalWorkSettlementEvidence {
    let backend_role = if physical.write_operation().is_some() {
        MediaOperationRole::PositionedWrite
    } else {
        MediaOperationRole::CreateNew
    };
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::Indeterminate,
        target: recovery_target(dispatched),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical
            .write_operation()
            .unwrap_or_else(|| physical.create_operation()),
        backend_role,
        completion: PhysicalWorkCompletionPosture::NotObserved,
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::Backend(physical.failure()),
    })
}

fn recovery_target(dispatched: &DispatchedPhysicalWork) -> PhysicalWorkRecoveryTarget {
    let scope = dispatched
        .intent()
        .scope()
        .wal_append_target()
        .expect("WAL segment creation work carries WAL scope");
    PhysicalWorkRecoveryTarget::WalArtifactInterval {
        segment: scope.segment(),
        generation: scope.generation(),
        offset: 0,
        byte_count: scope.byte_count(),
    }
}
