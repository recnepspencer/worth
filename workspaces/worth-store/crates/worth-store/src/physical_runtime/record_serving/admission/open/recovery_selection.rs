use crate::physical_runtime::{
    recovery::select_base, RecordBootstrapDenial, RecoveryFailureKind, RecoverySelectorReason,
};

use super::{
    load_selected_root, BootstrapTransitionFailure, CurrentRootAdmission,
    PhysicalRecordBootstrapOwner, RecordServingState,
};

#[allow(
    clippy::result_large_err,
    reason = "propagate the existing bootstrap admission failure intact"
)]
pub(super) fn load(
    mut admission: CurrentRootAdmission<'_>,
    bootstrap: PhysicalRecordBootstrapOwner,
) -> Result<RecordServingState, BootstrapTransitionFailure> {
    let candidates = select_base::candidates(
        admission.media,
        admission.expected_format,
        admission.generation,
    )
    .map_err(refuse)?;
    for generation in candidates {
        admission.generation = generation;
        match load_selected_root(admission.clone(), &bootstrap) {
            Ok(selected) => return Ok(selected),
            Err(BootstrapTransitionFailure::Denied(
                RecordBootstrapDenial::CurrentRootDamaged
                | RecordBootstrapDenial::FreeSpaceManifestDamaged,
            ))
            | Err(BootstrapTransitionFailure::Stale(_)) => {}
            Err(failure) => return Err(failure),
        }
    }
    Err(refuse(RecoveryFailureKind::CorruptRootSelector {
        reason: RecoverySelectorReason::NoIntactSelectedRoot,
    }))
}

fn refuse(kind: RecoveryFailureKind) -> BootstrapTransitionFailure {
    BootstrapTransitionFailure::Denied(RecordBootstrapDenial::Recovery(kind))
}
