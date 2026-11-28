//! Fresh keyed publication evidence gates transfer of original source custody.
use super::WorthQueryApplicationRecoveryRequestDenial as Denial;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryApplicationIdempotencyResolution as Resolution,
    WorthQueryManagedApplicationRecoveryDenial, WorthQueryOutputSourceEvidence,
    WorthQueryRecoveredApplicationCommitReceipt,
};

pub(in crate::application_entry::mutation) fn confirm<Source>(
    resolution: Resolution,
    original: impl FnOnce(WorthQueryRecoveredApplicationCommitReceipt) -> Option<Source>,
) -> Result<Source, Denial> {
    match resolution {
        Resolution::RecoveredCommitted(recorded) => original(recorded).ok_or_else(mismatch),
        Resolution::ReleasedOriginal(original) => Err(Denial::ReleasedOriginal(original)),
        Resolution::ProductUnpublished(effects) => Err(Denial::ProductUnpublished(effects)),
        Resolution::ProductPreparationPending(owner) => {
            Err(Denial::ProductPreparationPending(owner))
        }
        Resolution::Unseen | Resolution::IntentDrift => Err(mismatch()),
    }
}

pub(in crate::application_entry::mutation) fn retained(
    resolution: Resolution,
    receipt: &WorthQueryApplicationCommitReceipt,
) -> Result<WorthQueryOutputSourceEvidence, Denial> {
    if matches!(
        resolution,
        Resolution::ProductUnpublished(_) | Resolution::ProductPreparationPending(_)
    ) {
        return Err(mismatch());
    }
    confirm(resolution, |recorded| {
        receipt
            .matches_recorded_original(&recorded)
            .then(|| receipt.into())
    })
}

pub(in crate::application_entry::mutation) fn mismatch() -> Denial {
    Denial::Recovery(WorthQueryManagedApplicationRecoveryDenial::BindingMismatch)
}
