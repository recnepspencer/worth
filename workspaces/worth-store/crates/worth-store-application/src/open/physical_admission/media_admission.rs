//! Qualify the directory and hold its exclusive lease through recovery.
use super::{
    discard_pending, require_no_discard, unfinished_outcome,
    ApplicationHomePhysicalRefusalKind as Kind, Refusal, Stage,
};
use std::path::Path;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmissionError, FilesystemMediaAdmission, MediaAdmissionOutcome, MediaOwnedPhysicalRuntime,
    PhysicalRuntimeAdmission, PhysicalStore, StorageBudgetEnvelope,
};

pub(super) fn admit(
    root: &Path,
    admission: FilesystemMediaAdmission,
    budget: StorageBudgetEnvelope,
) -> Result<MediaOwnedPhysicalRuntime, Refusal> {
    require_no_discard(root)?;
    std::fs::create_dir_all(root)
        .map_err(|error| Refusal::new(Stage::RuntimeAdmission, error.to_string()))?;
    let runtime = PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root)
        .map_err(|_| Refusal::new(Stage::RuntimeAdmission, "Store runtime declaration refused"))?
        .with_storage_budget(budget.to_config())
        .map_err(|_| Refusal::new(Stage::RuntimeAdmission, "Store storage budget refused"))?;
    let runtime = PhysicalStore::admit(runtime).map_err(|failure| match failure {
        AdmissionError::DeclaredRootAlreadyAdmitted(_) => contended(),
        other => Refusal::new(Stage::RuntimeAdmission, other.to_string()),
    })?;
    finish(runtime.try_admit_filesystem_media(admission))
        .map_err(|failure| require_no_discard(root).err().unwrap_or(failure))
}

fn finish(outcome: MediaAdmissionOutcome) -> Result<MediaOwnedPhysicalRuntime, Refusal> {
    match outcome.into_raw() {
        TransitionOutcome::Success(media) => Ok(media),
        TransitionOutcome::Denied(denial) => {
            denial.into_runtime().close();
            Err(Refusal::new(
                Stage::MediaAdmission,
                "Store media admission denied",
            ))
        }
        TransitionOutcome::Deferred(deferred) => {
            deferred.into_runtime().close();
            Err(contended())
        }
        TransitionOutcome::Stale(stale) => {
            stale.into_runtime().close();
            Err(Refusal::new(Stage::MediaAdmission, "stale"))
        }
        TransitionOutcome::RebindRequired(rebind) => {
            rebind.into_runtime().close();
            Err(Refusal::new(Stage::MediaAdmission, "rebind required"))
        }
        TransitionOutcome::Failed(failure) if failure.mutation_owner_contended() => {
            Err(contended())
        }
        TransitionOutcome::Failed(failure) if failure.discard_pending() => Err(discard_pending()),
        TransitionOutcome::Failed(failure) if failure.relocated_store_root() => {
            let mut refusal = Refusal::new(
                Stage::RecoveryAdmission,
                "Store belongs to a different physical directory",
            );
            refusal.kind = Kind::RelocatedStoreRoot;
            refusal.recovery_effects = Some(0);
            Err(refusal)
        }
        other => Err(Refusal::new(
            Stage::MediaAdmission,
            unfinished_outcome(&other),
        )),
    }
}

fn contended() -> Refusal {
    let mut refusal = Refusal::new(Stage::MediaAdmission, "Store mutation owner is contended");
    refusal.kind = Kind::MutationOwnerContended;
    refusal
}
