//! The single-origin refusal classification of bundle and tail-append
//! failures. Callers ask the failure whether, and how, to retry instead of
//! re-deriving it from variants: a stale position is a refusal to refresh
//! and retry, never an indeterminate or fatal outcome.
use super::*;
use crate::physical_runtime::executor::RefusalDisposition as Disposition;
use crate::physical_runtime::{
    PhysicalMutationPreparationFailure, PhysicalMutationPreparationRefusal as Preparation,
};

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
            | Self::ProvenNoEffect(_)
            | Self::CohortLeaderLost {
                effect_possible: false,
            } => Disposition::RetryableBeforeEffects,
            Self::Journal { failure, .. } => journal_refusal(failure),
            Self::ChunkWrite(failure) => journal_refusal(failure),
            Self::Preparation(refusal) => preparation_refusal(refusal),
            Self::Idempotency(denial) => idempotency_refusal(*denial),
            Self::Empty
            | Self::ChunkCheckpoint
            | Self::PartiallyCommitted { .. }
            | Self::Batch(_)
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
        F::PositionGap { .. } | F::PositionConflict(_) => Disposition::RetryableBeforeEffects,
        F::StagedPredecessor | F::ProvenNoEffect(_) => Disposition::RetryableBeforeEffects,
        F::Preparation(refusal) => preparation_refusal(refusal),
        F::Idempotency(denial) => idempotency_refusal(*denial),
        F::Read(failure) => read_refusal(failure),
        F::EmptyPayload | F::AnchorTableFull | F::Batch(_) => Disposition::PolicyOrBudgetDenied,
        // Recovery, or inspection of the retained custody, establishes the
        // journal's fate before it admits another entry.
        F::Unresolved { .. }
        | F::Indeterminate(_)
        | F::CompletedWithoutRecord
        | F::OwnedStart(_)
        | F::OwnedPublication(_) => Disposition::MediaOrIntegrityFault,
    }
}

fn read_refusal(failure: &OrderedJournalReadFailure) -> Disposition {
    use OrderedJournalReadFailure as R;
    match failure {
        R::Damaged | R::Open(_) | R::Stream(_) => Disposition::MediaOrIntegrityFault,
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
        PhysicalMutationIdempotencyIssuanceDenial::DurabilityAuthorityReleased => {
            Disposition::CancelledOrShuttingDown
        }
        PhysicalMutationIdempotencyIssuanceDenial::LeaseGenerationExhausted => {
            Disposition::PolicyOrBudgetDenied
        }
    }
}
