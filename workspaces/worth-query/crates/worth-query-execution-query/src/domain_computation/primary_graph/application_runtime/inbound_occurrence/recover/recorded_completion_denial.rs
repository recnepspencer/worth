//! Existing callback denial topology retains source and execution causes during original continuation.
use crate::domain_computation::primary_graph::application_runtime::WorthQueryInboundAdmissionDenial as Denial;
use worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial as Outbox;
use worth_query_execution_contracts::facade::WorthQueryRecordedCompletionDenial as Cause;
use worth_query_execution_contracts::facade::{
    WorthQueryInboundCompletionReadDenial as Read, WorthQueryInboundTerminalIndexDenial as Index,
};

pub(super) fn recorded_completion_denial(denial: &Cause) -> Denial {
    match denial {
        Cause::World(cause) => world(*cause),
        Cause::Refused(cause) => {
            use worth_runtime_world::facade::WorldRecoveredContinuationDenial as Refusal;
            match cause {
                Refusal::Admission(cause) => world(*cause),
                Refusal::PredecessorChanged => Denial::RecoveryStaleProduct,
                Refusal::Durable(_)
                | Refusal::Readmission(_)
                | Refusal::History(_)
                | Refusal::Retention(_)
                | Refusal::NoOwnerEffect
                | Refusal::OwnerEffectsMismatch { .. }
                | Refusal::SignalLeg(_) => Denial::RecoveryUnavailable,
            }
        }
        Cause::Source(cause) => match cause {
            Read::SourceRead(cause) => Denial::OwnerReadDenied(*cause),
            Read::ReadRequest(cause) => read_request(*cause),
            Read::AmbiguousCorrelation
            | Read::Malformed
            | Read::CommitUnavailable
            | Read::ReconstructionWorkExhausted => Denial::RecoveryUnavailable,
        },
        Cause::Terminal(cause) => match cause {
            Index::SourceRead(cause) => Denial::OwnerReadDenied(*cause),
            Index::ReadRequest(cause) => read_request(*cause),
            Index::IndexUnavailable
            | Index::ReconstructionWorkExhausted
            | Index::WorldPairMismatch
            | Index::NotExpired => Denial::TerminalCleanupUnavailable,
        },
        Cause::Pending | Cause::EvidenceRequired | Cause::Indeterminate => {
            Denial::RecoveryUnavailable
        }
        Cause::PublicationMismatch => Denial::ForeignOwner,
    }
}

fn read_request(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
) -> Denial {
    Denial::OwnerReadDenied(Outbox::ReadExecution(
        worth_query_execution_contracts::facade::relational_execution_kind(cause, None),
    ))
}

fn world(cause: worth_runtime_world::facade::RuntimeWorldRecoveryDenial) -> Denial {
    use worth_runtime_world::facade::RuntimeWorldRecoveryDenial as World;
    match cause {
        World::ForeignHandle | World::StaleIncarnation | World::OriginalSourceMismatch => {
            Denial::ForeignOwner
        }
        World::Busy
        | World::CallerCapabilityLive
        | World::ContinuationAlreadyStarted
        | World::ReleaseAlreadyStarted => Denial::PublicationInProgress,
        World::HomeProgramTransitionRequired
        | World::RecoveredCustodyRequired
        | World::ContinuationAlreadyCommitted
        | World::ReopenRequired
        | World::OwnerUnavailable(_)
        | World::MissingRecord
        | World::TooYoung
        | World::ClockRegressed
        | World::SettlementRequired
        | World::SettlementEvidenceUnavailable
        | World::OriginalSourceUnavailable
        | World::OutputCapacityExhausted
        | World::CrossBranchRefused => Denial::RecoveryUnavailable,
    }
}
