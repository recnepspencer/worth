//! The single-origin refusal classification of bundle and tail-append
//! failures. Callers ask the failure whether, and how, to retry instead of
//! re-deriving it from variants: a stale position is a refusal to refresh
//! and retry, never an indeterminate or fatal outcome, while media/integrity,
//! cancellation/shutdown, and budget denials preserve their exact posture.
use super::*;
use crate::physical_runtime::durability::{
    PhysicalDurabilityGroupAdmissionDenial as GroupDenial,
    PhysicalMutationPreSealAdmissionDetail as PreSeal,
    PhysicalMutationProvenNoEffectCause as NoEffect, PhysicalWalAppendFailureCause as WalAppend,
    PhysicalWalGroupAppendFailureCause as WalGroup, PhysicalWalReservationDenial as WalReservation,
    ProvenNoEffectPhysicalMutation,
};
use crate::physical_runtime::executor::RefusalDisposition as Disposition;
use crate::physical_runtime::{
    PhysicalMutationPreparationDenial, PhysicalMutationPreparationFailure,
    PhysicalMutationPreparationRefusal as Preparation, PhysicalReadProtectionDenial,
    RecordAppendDenial,
};

#[cfg(test)]
mod tests;

impl OrderedJournalBundleFailure {
    /// How a caller may proceed after this refusal; `None` when the failure
    /// is not a refusal before effects and its journals stay unresolved
    /// until recovery establishes their fate.
    pub fn refusal_disposition(&self) -> Option<Disposition> {
        Some(match self {
            Self::Indeterminate(_)
            | Self::UnresolvedDuplicate
            | Self::CompletedWithoutRecords
            | Self::CohortLeaderLost {
                effect_possible: true,
            } => return None,
            Self::OriginalRequestStopped(_) => Disposition::CancelledOrShuttingDown,
            Self::WriterBusy
            | Self::StagedPredecessor
            | Self::CohortLeaderLost {
                effect_possible: false,
            } => Disposition::RetryableBeforeEffects,
            Self::ProvenNoEffect(fate) => proven_no_effect_refusal(fate),
            Self::Journal { failure, .. } => journal_refusal(failure),
            Self::ChunkWrite(failure) => journal_refusal(failure),
            Self::Batch(denial) => record_append_refusal(denial),
            Self::Preparation(refusal) => preparation_refusal(refusal),
            Self::Idempotency(denial) => idempotency_refusal(*denial),
            Self::Empty
            | Self::ChunkCheckpoint
            | Self::PartiallyCommitted { .. }
            | Self::Staging(_)
            | Self::FollowerRefused { .. } => Disposition::PolicyOrBudgetDenied,
        })
    }
}

/// One journal's refusal of its entry before any effect.
fn journal_refusal(failure: &OrderedJournalPublicationFailure) -> Disposition {
    use OrderedJournalPublicationFailure as F;
    match failure {
        // The journal moved past the caller's observation: refresh the head
        // and retry.
        F::PositionGap { .. } | F::PositionConflict(_) | F::StagedPredecessor => {
            Disposition::RetryableBeforeEffects
        }
        F::ProvenNoEffect(fate) => proven_no_effect_refusal(fate),
        F::Batch(denial) => record_append_refusal(denial),
        F::Preparation(refusal) => preparation_refusal(refusal),
        F::Idempotency(denial) => idempotency_refusal(*denial),
        F::Read(failure) => read_refusal(failure),
        F::EmptyPayload | F::AnchorTableFull => Disposition::PolicyOrBudgetDenied,
        // Recovery, or inspection of the retained custody, establishes the
        // journal's fate before it admits another entry.
        F::Unresolved { .. }
        | F::Indeterminate(_)
        | F::CompletedWithoutRecord
        | F::OwnedStart(_)
        | F::OwnedPublication(_) => Disposition::MediaOrIntegrityFault,
    }
}

fn proven_no_effect_refusal(fate: &ProvenNoEffectPhysicalMutation) -> Disposition {
    match fate.cause() {
        NoEffect::CancelledBeforeGroupSeal | NoEffect::WorkerUnavailableBeforeGroupSeal => {
            Disposition::CancelledOrShuttingDown
        }
        NoEffect::DeadlineElapsedBeforeGroupSeal
        | NoEffect::ScopeConflict
        | NoEffect::SourceChanged => Disposition::RetryableBeforeEffects,
        NoEffect::RetentionPressure => Disposition::PolicyOrBudgetDenied,
        NoEffect::WalAppendDidNotStart => Disposition::MediaOrIntegrityFault,
        NoEffect::AdmissionDeniedBeforeGroupSeal => fate
            .admission_detail()
            .map_or(Disposition::MediaOrIntegrityFault, admission_detail_refusal),
    }
}

fn admission_detail_refusal(detail: &PreSeal) -> Disposition {
    match detail {
        PreSeal::PublicationReclaimFenced => Disposition::RetryableBeforeEffects,
        PreSeal::RecordPlanning(denial) => record_append_refusal(denial),
        PreSeal::WalAdmission(cause) => wal_admission_refusal(cause),
        PreSeal::GroupAdmission(denial) => group_admission_refusal(*denial),
    }
}

fn wal_admission_refusal(cause: &WalGroup) -> Disposition {
    match cause {
        WalGroup::RuntimeReleased | WalGroup::OriginalRequestCancelled => {
            Disposition::CancelledOrShuttingDown
        }
        WalGroup::OriginalRequestDeadlineElapsed => Disposition::RetryableBeforeEffects,
        WalGroup::PublicationGrowth => Disposition::PolicyOrBudgetDenied,
        WalGroup::SignalClockUnavailable => Disposition::MediaOrIntegrityFault,
        WalGroup::Reservation(denial) => wal_reservation_refusal(denial),
        WalGroup::Append(cause) => wal_append_refusal(cause),
    }
}

fn wal_append_refusal(cause: &WalAppend) -> Disposition {
    match cause {
        WalAppend::RuntimeReleased | WalAppend::SubmissionStale(_) => {
            Disposition::CancelledOrShuttingDown
        }
        WalAppend::SubmissionDeferred(_) => Disposition::RetryableBeforeEffects,
        WalAppend::SubmissionDenied(_) => Disposition::PolicyOrBudgetDenied,
        WalAppend::PreEffect(denial) => denial.disposition(),
        WalAppend::Dispatch(denial) => denial.disposition(),
        WalAppend::SubmissionFailed(_)
        | WalAppend::Command(_)
        | WalAppend::MediaDeniedBeforeEffect(_) => Disposition::MediaOrIntegrityFault,
    }
}

fn wal_reservation_refusal(denial: &WalReservation) -> Disposition {
    match denial {
        WalReservation::PublicationAuthorityReleased | WalReservation::StaleRuntime => {
            Disposition::CancelledOrShuttingDown
        }
        WalReservation::AppendInFlight | WalReservation::RecordAnchorConflict => {
            Disposition::RetryableBeforeEffects
        }
        WalReservation::InspectionRequired | WalReservation::DuplicateUnresolved => {
            Disposition::MediaOrIntegrityFault
        }
        WalReservation::DataPlanning(denial) => record_append_refusal(denial),
        WalReservation::ForeignStore
        | WalReservation::SignalProfileMismatch
        | WalReservation::LsnExhausted
        | WalReservation::DataPlanBinding(_)
        | WalReservation::FramePlanning(_)
        | WalReservation::GroupFrameBytesExceedSegmentLimit { .. }
        | WalReservation::SegmentInventoryLimitReached { .. }
        | WalReservation::SegmentIdentityExhausted => Disposition::PolicyOrBudgetDenied,
    }
}

fn group_admission_refusal(denial: GroupDenial) -> Disposition {
    match denial {
        GroupDenial::AuthorityReleased | GroupDenial::IdempotencyAuthorityReleased => {
            Disposition::CancelledOrShuttingDown
        }
        GroupDenial::QueueAgeExceeded { .. } => Disposition::RetryableBeforeEffects,
        GroupDenial::DuplicateUnresolvedMutation
        | GroupDenial::IdempotencyReopenedUnresolved
        | GroupDenial::QueueClockRegressed => Disposition::MediaOrIntegrityFault,
        GroupDenial::GroupIdentityExhausted
        | GroupDenial::WidthExceeded { .. }
        | GroupDenial::AggregateBytesExceeded { .. }
        | GroupDenial::DuplicateMutationIdentity
        | GroupDenial::DuplicateMemberIdentity
        | GroupDenial::DuplicateIdempotencyIdentity
        | GroupDenial::ForeignStore
        | GroupDenial::ForeignRuntime
        | GroupDenial::DurabilityPolicyMismatch
        | GroupDenial::SignalProfileMismatch
        | GroupDenial::DurabilityBasisMismatch
        | GroupDenial::IdempotencyBindingMismatch
        | GroupDenial::IdempotencyAlreadyGroupSealed
        | GroupDenial::IdempotencyProvenNoEffect => Disposition::PolicyOrBudgetDenied,
    }
}

fn record_append_refusal(denial: &RecordAppendDenial) -> Disposition {
    match denial {
        RecordAppendDenial::RecordAnchorConflict => Disposition::RetryableBeforeEffects,
        RecordAppendDenial::PublicationAuthorityReleased => Disposition::CancelledOrShuttingDown,
        RecordAppendDenial::ServingRequiresInspection
        | RecordAppendDenial::PublishedLayoutDamaged
        | RecordAppendDenial::BackendUnavailable(_)
        | RecordAppendDenial::PhysicalWorkUnavailable(_)
        | RecordAppendDenial::PhysicalReadWorkUnavailable(_) => Disposition::MediaOrIntegrityFault,
        RecordAppendDenial::EmptyBatch
        | RecordAppendDenial::BatchRecordLimitExceeded
        | RecordAppendDenial::BatchByteLimitExceeded { .. }
        | RecordAppendDenial::RecordTooLarge
        | RecordAppendDenial::InlinePageFull
        | RecordAppendDenial::BlobRecordRequiresStoreOwner
        | RecordAppendDenial::BlobMovementSourceClassMismatch
        | RecordAppendDenial::BlobMovementUnsupportedTier
        | RecordAppendDenial::InvalidBlobRecord
        | RecordAppendDenial::ReuseSourceChanged
        | RecordAppendDenial::ReuseSourceInvalid
        | RecordAppendDenial::ReuseDestinationInvalid
        | RecordAppendDenial::DerivedDirectoryRequiresStoreOwner
        | RecordAppendDenial::InvalidDerivedDirectory
        | RecordAppendDenial::DerivedDirectorySourceChanged
        | RecordAppendDenial::InvalidRecordAnchorAdvance
        | RecordAppendDenial::BTreeNodeRequiresStoreOwner
        | RecordAppendDenial::InvalidBTreeNode
        | RecordAppendDenial::ReclaimFenceUnavailable
        | RecordAppendDenial::RootGenerationExhausted
        | RecordAppendDenial::RecordIdentityExhausted
        | RecordAppendDenial::PhysicalIdentityExhausted
        | RecordAppendDenial::IdentityEntropyUnavailable
        | RecordAppendDenial::PlacementFormatMismatch
        | RecordAppendDenial::ManifestCapacityMigrationRequired
        | RecordAppendDenial::RewriteSpanNotLive
        | RecordAppendDenial::PhysicalPressure
        | RecordAppendDenial::PlanningAllocationUnavailable { .. }
        | RecordAppendDenial::ArenaAllocationUnavailable(_)
        | RecordAppendDenial::RetentionPressure
        | RecordAppendDenial::ResidencyUnavailable(_) => Disposition::PolicyOrBudgetDenied,
    }
}

fn read_refusal(failure: &OrderedJournalReadFailure) -> Disposition {
    use OrderedJournalReadFailure as R;
    match failure {
        R::Damaged | R::Open(_) | R::Stream(_) => Disposition::MediaOrIntegrityFault,
        R::Protection(PhysicalReadProtectionDenial::Revoked)
        | R::Execution(worth_execution::WorkCeilingDenial::Stopped(_)) => {
            Disposition::CancelledOrShuttingDown
        }
        R::Protection(PhysicalReadProtectionDenial::ReclaimFenced) => {
            Disposition::RetryableBeforeEffects
        }
        R::EmptyReadBuffer
        | R::PreviouslyRefused
        | R::ForeignReader
        | R::Execution(_)
        | R::Protection(_)
        | R::NotFound { .. }
        | R::LimitExceeded { .. } => Disposition::PolicyOrBudgetDenied,
    }
}

fn preparation_refusal(refusal: &Preparation) -> Disposition {
    match refusal {
        Preparation::Deferred(_) => Disposition::RetryableBeforeEffects,
        Preparation::Stale(_) => Disposition::CancelledOrShuttingDown,
        Preparation::Denied(PhysicalMutationPreparationDenial::RecordAppend(denial)) => {
            record_append_refusal(denial)
        }
        Preparation::Failed(PhysicalMutationPreparationFailure::Stream(_)) => {
            Disposition::MediaOrIntegrityFault
        }
        Preparation::Denied(_) | Preparation::RebindRequired(_) | Preparation::Failed(_) => {
            Disposition::PolicyOrBudgetDenied
        }
    }
}

fn idempotency_refusal(denial: PhysicalMutationIdempotencyIssuanceDenial) -> Disposition {
    match denial {
        PhysicalMutationIdempotencyIssuanceDenial::Shutdown(denial) => denial.disposition(),
        PhysicalMutationIdempotencyIssuanceDenial::DurabilityAuthorityReleased => {
            Disposition::CancelledOrShuttingDown
        }
        PhysicalMutationIdempotencyIssuanceDenial::LeaseGenerationExhausted => {
            Disposition::PolicyOrBudgetDenied
        }
    }
}
