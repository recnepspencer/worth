//! What a refused record append or preparation says about its own cause.
use std::{error::Error, fmt};

use super::append::RecordAppendDenial as Append;
use super::durable_preparation::{
    PhysicalMutationPreparationDeferred as Deferred, PhysicalMutationPreparationDenial as Denial,
    PhysicalMutationPreparationFailure as Failure,
    PhysicalMutationPreparationRebindRequired as Rebind,
    PhysicalMutationPreparationRefusal as Refusal, PhysicalMutationPreparationStale as Stale,
};
use super::streaming::{RecordStreamFailure, RecordStreamFailureKind as Stream};

impl fmt::Display for Append {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::BatchByteLimitExceeded {
                required_bytes,
                maximum_bytes,
            } => {
                return write!(
                    formatter,
                    "the record batch holds {required_bytes} bytes; the append limit is {maximum_bytes} bytes"
                )
            }
            Self::PlanningAllocationUnavailable { requested, .. } => {
                return write!(
                    formatter,
                    "append planning could not allocate {requested} bytes"
                )
            }
            Self::EmptyBatch => "the record batch is empty",
            Self::BatchRecordLimitExceeded => "the record batch exceeds the append record limit",
            Self::RecordTooLarge => "a record is larger than the record format admits",
            Self::InlinePageFull => "the inline page has no room for the record",
            Self::BlobRecordRequiresStoreOwner
            | Self::DerivedDirectoryRequiresStoreOwner
            | Self::BTreeNodeRequiresStoreOwner => "the record kind is written only by Store",
            Self::BlobMovementSourceClassMismatch => {
                "the moved blob is not in its declared storage class"
            }
            Self::BlobMovementUnsupportedTier => "the blob's destination tier is unsupported",
            Self::InvalidBlobRecord => "the blob record is invalid",
            Self::ReuseSourceChanged => "the reused record changed",
            Self::ReuseSourceInvalid => "the reused record is invalid",
            Self::ReuseDestinationInvalid => "the reuse destination is invalid",
            Self::InvalidDerivedDirectory => "the derived directory is invalid",
            Self::DerivedDirectorySourceChanged => "the derived directory's source changed",
            Self::InvalidRecordAnchorAdvance => "the record anchor cannot advance as requested",
            Self::RecordAnchorConflict => "the record anchor is not at the expected generation",
            Self::InvalidBTreeNode => "the B-tree node is invalid",
            Self::ReclaimFenceUnavailable => "the reclaim fence is unavailable",
            Self::RootGenerationExhausted => "root generations are exhausted",
            Self::RecordIdentityExhausted => "record identities are exhausted",
            Self::PhysicalIdentityExhausted => "physical identities are exhausted",
            Self::IdentityEntropyUnavailable => "identity entropy is unavailable",
            Self::BackendUnavailable(_) => "the storage backend refused the append",
            Self::ServingRequiresInspection => "the physical runtime requires inspection",
            Self::PublicationAuthorityReleased => "the publication authority was released",
            Self::PhysicalWorkUnavailable(_) => "physical mutation work is unavailable",
            Self::PhysicalReadWorkUnavailable(_) => "physical read work is unavailable",
            Self::PlacementFormatMismatch => "the placement policy uses another record format",
            Self::ManifestCapacityMigrationRequired => {
                "the manifest capacity must be migrated first"
            }
            Self::PublishedLayoutDamaged => "the published layout is damaged",
            Self::RewriteSpanNotLive => "the rewrite names no live source",
            Self::PhysicalPressure => "physical memory has no room for the append",
            Self::ArenaAllocationUnavailable(_) => "the extent arena did not admit the append",
            Self::RetentionPressure => "retained storage has no room for the append",
            Self::ResidencyUnavailable(_) => "page residency is unavailable for the append",
        };
        formatter.write_str(text)
    }
}

impl Error for Append {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PlanningAllocationUnavailable { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Denied(Denial::RecordAppend(_)) => "the append was denied before any effect",
            Self::Denied(Denial::IdempotencyConflict) => {
                "the idempotency key is bound to another mutation"
            }
            Self::Denied(Denial::IdempotencyExpired) => "the idempotency key expired",
            Self::Deferred(Deferred::PreparedRecordSlots { required_records }) => {
                return write!(
                    formatter,
                    "preparation has no room for {required_records} record slots"
                )
            }
            Self::Deferred(Deferred::PreparedPayloadBytes { required_bytes }) => {
                return write!(
                    formatter,
                    "preparation has no room for {required_bytes} payload bytes"
                )
            }
            Self::Deferred(Deferred::PendingUnresolvedLimitReached) => {
                "the pending mutation limit is reached"
            }
            Self::Deferred(Deferred::LiveBindingLimitReached) => {
                "the live idempotency binding limit is reached"
            }
            Self::Stale(
                Stale::PublicationAuthorityReleased
                | Stale::DurabilityAuthorityReleased
                | Stale::WorkOwnerReleased
                | Stale::SignalOwnerUnavailable,
            ) => "a Store owner the mutation needs was released",
            Self::Stale(Stale::LifecycleGenerationAdvanced) => {
                "the physical runtime's lifecycle generation advanced"
            }
            Self::Stale(Stale::AdmissionStopped) => "the physical runtime stopped admitting work",
            Self::RebindRequired(
                Rebind::ForeignStore | Rebind::ForeignRuntime | Rebind::ForeignDurabilityPolicy,
            ) => "the mutation belongs to another Store owner",
            Self::Failed(Failure::Stream(_)) => "the payload stream failed",
            Self::Failed(Failure::CanonicalRequestRejected) => {
                "the mutation's canonical request was rejected"
            }
            Self::Failed(Failure::OperationIdentityExhausted) => {
                "operation identities are exhausted"
            }
        };
        formatter.write_str(text)
    }
}

impl Error for Refusal {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Denied(Denial::RecordAppend(denial)) => Some(denial),
            Self::Failed(Failure::Stream(failure)) => Some(failure),
            _ => None,
        }
    }
}

impl fmt::Display for RecordStreamFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.kind() {
            Stream::ServingRequiresInspection => "the physical runtime requires inspection",
            Stream::PhysicalPressure => "physical memory has no room for the record stream",
            Stream::ProducerRejected => "the record producer stopped",
            Stream::SourceEndedEarly => "the record source ended early",
            Stream::SourceExceededDeclaredLength => {
                "the record source exceeded its declared length"
            }
            Stream::InvalidTransferCount => "the record source reported an invalid transfer",
            Stream::Backend => "the storage backend failed the record stream",
            Stream::SchedulerUnavailable => "the storage scheduler is unavailable",
            Stream::SelectedDataFrameChecksumDamaged => "a data frame's checksum is damaged",
            Stream::RuntimeReleased => "the physical runtime was released",
            Stream::ResidencyUnavailable(_) => "page residency is unavailable for the stream",
            Stream::ArtifactUnavailable => "the record's artifact is unavailable",
            Stream::ArtifactDamaged => "the record's artifact is damaged",
            Stream::FormatMismatch => "the record's format does not match",
            Stream::StalePlacement => "the record's placement is stale",
        })
    }
}
impl Error for RecordStreamFailure {}
