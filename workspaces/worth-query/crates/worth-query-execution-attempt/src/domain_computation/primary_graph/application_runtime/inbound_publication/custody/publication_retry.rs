//! A refused completion stays ready for the next bounded maintenance pass.
use super::super::installed_transport::InstalledTransportPublicationDenial as Denial;
use crate::domain_computation::primary_graph::provider::WorthQueryInboundCompletionPreparationDenial as Preparation;
use worth_query_execution_lineage::facade::transport_dispatch_outcome::InstalledTransportPendingReason as Pending;

impl Denial {
    pub fn pending_reason(self) -> Pending {
        match self {
            Denial::ExecutionDenied(cause) => Pending::ExecutionRequest(cause),
            Denial::CompletionPreparation(preparation) => match preparation {
                Preparation::ExecutionDenied { stage, kind } => {
                    Pending::ExecutionDenied { stage, kind }
                }
                Preparation::ExecutionControlStopped { stage, kind } => {
                    Pending::ExecutionControlStopped { stage, kind }
                }
                Preparation::AllocationDenied { stage, kind, requested_payload_bytes } => Pending::AllocationDenied { stage, kind, requested_payload_bytes },
                Preparation::StagingAllocationDenied { kind, requested_payload_bytes } => Pending::AllocationDenied {
                    stage: crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialStage::EffectLowering,
                    kind, requested_payload_bytes,
                },
                Preparation::StagingCardinalityOverflow => Pending::StagingCardinalityOverflow,
                Preparation::StagingInputDirectoryAllocationDenied { requested_batches } => Pending::InputDirectoryAllocationDenied { requested_batches },
                Preparation::OriginalOutboxNotAnEntity
                | Preparation::ForeignOrStaleBasis
                | Preparation::StagingUnavailable
                | Preparation::ValidationUnavailable
                | Preparation::PreparationUnavailable
                | Preparation::SnapshotUnavailable
                | Preparation::InstalledBindingMismatch
                | Preparation::DomainOperationRequired
                | Preparation::DispatchOwnerMismatch => Pending::PublicationRetryRequired,
            },
            Denial::PublicationPermit => Pending::PublicationAtCapacity,
            Denial::ForeignRelationalRuntime
            | Denial::ForeignProductWorld
            | Denial::OriginalPublicationCommitMismatch
            | Denial::BindingUnavailable
            | Denial::TerminalIndexUnavailable
            | Denial::CorrelationAlreadyOwned
            | Denial::ProductAdmission => Pending::PublicationRetryRequired,
        }
    }
}

mod court_doors_for_test;
