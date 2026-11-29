//! Recorded envelopes return only authentic original owner outcomes.
use super::*;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationIdempotencyResolution as Resolution,
    WorthQueryApplicationIdempotencyResolutionDenial,
};
pub(super) fn recorded(
    resolution: Resolution,
) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryApplicationIdempotencyResolutionDenial> {
    Ok(match resolution {
        Resolution::RecoveredCommitted(receipt) => {
            WorthQueryEditEnvelopeOutcome::RecoveredCommitted(receipt)
        }
        Resolution::IntentDrift => WorthQueryEditEnvelopeOutcome::IdempotencyIntentDrift,
        Resolution::ProductUnpublished(owner) => WorthQueryEditEnvelopeOutcome::Uncommitted(
            WorthQueryApplicationUncommitted::ProductUnpublished(owner),
        ),
        Resolution::ProductPreparationPending(owner) => WorthQueryEditEnvelopeOutcome::Uncommitted(
            WorthQueryApplicationUncommitted::ProductPreparationPending(owner),
        ),
        Resolution::ReleasedOriginal(_) => {
            return Err(
                WorthQueryApplicationIdempotencyResolutionDenial::original_effect_released(),
            );
        }
        Resolution::Unseen => WorthQueryEditEnvelopeOutcome::Unseen,
    })
}
