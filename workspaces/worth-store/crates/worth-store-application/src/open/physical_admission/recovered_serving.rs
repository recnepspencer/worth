//! Admit recovered serving custody after the recovery frame has returned.
use super::{
    admit_durability, profile, unfinished_outcome, ApplicationHomeServingOpenCause as Cause,
    ApplicationHomeServingOpenRefusal, PhysicalOpening, Refusal, Stage,
};
use std::path::Path;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    FilesystemMediaAdmission, PhysicalRecordOpen, PhysicalRecoveryYieldpointStage,
    PhysicalRuntimeAdmission, PhysicalStore, RecordStoreOpenOutcome,
    RecoveredMediaOwnedPhysicalRuntime, RecoveredPhysicalServingHandoff, ServingPhysicalRuntime,
};

/// No serving-handoff result storage is retained by the physical recovery caller.
#[inline(never)]
pub(super) fn handoff_from_recovery_outcome(
    outcome: worth_store_recovery_runtime::PhysicalRecoveryOutcome,
) -> Result<RecoveredPhysicalServingHandoff, Refusal> {
    match outcome {
        worth_store_recovery_runtime::PhysicalRecoveryOutcome::Recovered(handoff) => handoff
            .into_core()
            .into_serving_handoff()
            .ok_or_else(|| Refusal::new(Stage::Recovery, "selected custody missing")),
        other => Err(super::recovery_refusal::classify(other)),
    }
}

#[inline(never)]
pub(super) fn open(
    root: &Path,
    opening: PhysicalOpening,
    handoff: RecoveredPhysicalServingHandoff,
) -> Result<ServingPhysicalRuntime, Refusal> {
    if let Some(yieldpoint) = &opening.recovery_yieldpoint
        && yieldpoint
            .pause_after(PhysicalRecoveryYieldpointStage::ServingHandoff)
            .is_interrupted()
    {
        return Err(Refusal::new(Stage::Recovery, "serving handoff interrupted"));
    }
    let commit = opening.commit_durability;
    let media = admit_media(root, opening.media, handoff)?;
    let serving = open_record_store(media, commit)?;
    release_abandoned_staging(&serving);
    Ok(serving)
}

/// Releases the chunks a checkpoint left staged when the Home stopped before
/// finalizing it, so their space is not held until the next checkpoint. A
/// refused release keeps the ledger intact: the next checkpoint's staging
/// session releases it before it stages anything.
fn release_abandoned_staging(serving: &ServingPhysicalRuntime) {
    let Ok(records) = serving.anchored_records() else {
        return;
    };
    let deadline =
        worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(120_000)
            .expect("fixed positive physical policy");
    if let Err(deferred) = records.reclaim_abandoned_staging(profile::placement(), deadline) {
        drop(deferred);
    }
}

#[inline(never)]
fn admit_media(
    root: &Path,
    media: FilesystemMediaAdmission,
    handoff: RecoveredPhysicalServingHandoff,
) -> Result<RecoveredMediaOwnedPhysicalRuntime, Refusal> {
    let admission = PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root)
        .map_err(|error| Refusal::new(Stage::RuntimeAdmission, format!("{error:?}")))?
        .with_storage_budget(profile::budget_config())
        .map_err(|error| Refusal::new(Stage::RuntimeAdmission, format!("{error:?}")))?;
    let runtime = PhysicalStore::admit(admission)
        .map_err(|error| Refusal::new(Stage::RuntimeAdmission, format!("{error:?}")))?;
    match handoff.admit_serving(runtime, media).into_raw() {
        TransitionOutcome::Success(media) => Ok(media),
        other => Err(Refusal::new(
            Stage::MediaAdmission,
            unfinished_outcome(&other),
        )),
    }
}

#[inline(never)]
fn open_record_store(
    media: RecoveredMediaOwnedPhysicalRuntime,
    commit: worth_store::physical_runtime::StoreCommitDurability,
) -> Result<ServingPhysicalRuntime, Refusal> {
    let durability = admit_durability(media.physical_durability_admission_basis(), commit)?;
    let open = PhysicalRecordOpen::new(profile::record_format(), profile::access(), durability)
        .with_residency_policy(profile::residency())
        .with_journal_registry(crate::registry::registry());
    finish_record_open(media.open_record_store(open))
}

fn finish_record_open(outcome: RecordStoreOpenOutcome) -> Result<ServingPhysicalRuntime, Refusal> {
    let (cause, release) = match outcome.into_raw() {
        TransitionOutcome::Success(serving) => return Ok(serving),
        TransitionOutcome::Denied(denial) => {
            let cause = Cause::Denied(denial.reason());
            (cause, denial.into_runtime().close().release())
        }
        TransitionOutcome::Deferred(never) => match never {},
        TransitionOutcome::Stale(stale) => {
            let cause = Cause::Stale(stale.reason());
            (cause, stale.into_runtime().close().release())
        }
        TransitionOutcome::RebindRequired(rebind) => {
            let cause = Cause::RebindRequired(rebind.reason());
            (cause, rebind.into_runtime().close().release())
        }
        TransitionOutcome::Failed(failure) => {
            (Cause::Failed(failure.cause()), failure.terminal().release())
        }
    };
    Err(Refusal::from_serving_open(
        ApplicationHomeServingOpenRefusal::new(cause, release),
    ))
}

#[cfg(test)]
mod tests;
