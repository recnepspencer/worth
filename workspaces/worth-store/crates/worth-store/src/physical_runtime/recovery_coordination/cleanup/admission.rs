use worth_proof::TransitionOutcome;

use crate::physical_runtime::work::PhysicalWalReclamationScope;
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalMutationWorkRequest,
    PhysicalReadWorkRequest, PhysicalWorkAdmission, PhysicalWorkConsumerHandle, PhysicalWorkScope,
    ResourceAdmittedPhysicalWork,
};

use super::super::PhysicalRecoveryCoordination;

mod denial;
pub use denial::{
    PhysicalRecoveryCleanupAdmissionDenial, PhysicalRecoveryCleanupAdmissionDenialKind,
};

pub(super) fn read(
    coordination: &PhysicalRecoveryCoordination,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    let ready = ready(coordination, submit_read(coordination)?)?;
    admit_foreground_read(coordination, ready)
}

pub(super) fn removal(
    coordination: &PhysicalRecoveryCoordination,
    scope: PhysicalWalReclamationScope,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    let ready = ready(coordination, submit_removal(coordination, scope)?)?;
    admit_background_removal(coordination, ready)
}

fn submit_read(
    coordination: &PhysicalRecoveryCoordination,
) -> Result<
    crate::physical_runtime::PhysicalWorkSubmissionReceipt,
    PhysicalRecoveryCleanupAdmissionDenial,
> {
    let request = PhysicalReadWorkRequest::new(
        PhysicalWorkScope::artifact(
            worth_store_physical_format::RecordArtifactFile::CurrentRootSelector,
        ),
        coordination.bases[0].clone(),
        coordination.work_security,
    )
    .map_err(|_| request_denial())?;
    match coordination
        .submission
        .read_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => Ok(receipt),
        TransitionOutcome::Denied(denial) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionDenied(denial),
        )),
        TransitionOutcome::Deferred(deferred) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionDeferred(deferred),
        )),
        TransitionOutcome::Stale(stale) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionStale(stale),
        )),
        TransitionOutcome::RebindRequired(rebind) => match rebind {},
        TransitionOutcome::Failed(failure) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionFailed(failure),
        )),
    }
}

fn admit_foreground_read(
    coordination: &PhysicalRecoveryCoordination,
    ready: crate::physical_runtime::ReadyPhysicalWork,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    dispatch(coordination, ready, PhysicalDispatchRoute::RecordRead)
}

fn submit_removal(
    coordination: &PhysicalRecoveryCoordination,
    scope: PhysicalWalReclamationScope,
) -> Result<
    crate::physical_runtime::PhysicalWorkSubmissionReceipt,
    PhysicalRecoveryCleanupAdmissionDenial,
> {
    let request = PhysicalMutationWorkRequest::wal_reclamation(
        scope,
        coordination.bases[3].clone(),
        coordination.work_security,
    )
    .map_err(|_| request_denial())?;
    match coordination
        .submission
        .mutation_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => Ok(receipt),
        TransitionOutcome::Denied(denial) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionDenied(denial),
        )),
        TransitionOutcome::Deferred(deferred) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionDeferred(deferred),
        )),
        TransitionOutcome::Stale(stale) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionStale(stale),
        )),
        TransitionOutcome::RebindRequired(rebind) => match rebind {},
        TransitionOutcome::Failed(failure) => Err(before_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::SubmissionFailed(failure),
        )),
    }
}

fn admit_background_removal(
    coordination: &PhysicalRecoveryCoordination,
    ready: crate::physical_runtime::ReadyPhysicalWork,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    #[cfg(feature = "certification-test-authority")]
    if coordination.take_certification_cleanup_background_deferral() {
        let consumer = ready.consumer_handle();
        return Err(after_cancel(
            coordination,
            consumer,
            PhysicalRecoveryCleanupAdmissionDenialKind::Deferred,
        ));
    }
    let route = PhysicalDispatchRoute::Background(PhysicalBackgroundFamily::WalReclamation);
    dispatch(coordination, ready, route)
}

/// Rechecks recovery currency and dispatches `ready` on `route`, cancelling
/// its consumer before any effect when either refuses.
fn dispatch(
    coordination: &PhysicalRecoveryCoordination,
    ready: crate::physical_runtime::ReadyPhysicalWork,
    route: PhysicalDispatchRoute,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    let consumer = ready.consumer_handle();
    PhysicalWorkAdmission::require_current_recovery(&coordination.submission, ready.intent())
        .map_err(|denial| {
            after_cancel(
                coordination,
                consumer,
                PhysicalRecoveryCleanupAdmissionDenialKind::PreEffect(denial),
            )
        })?;
    coordination.dispatch.admit(ready, route).map_err(|denial| {
        after_cancel(
            coordination,
            consumer,
            PhysicalRecoveryCleanupAdmissionDenialKind::Dispatch(denial),
        )
    })
}

fn ready(
    coordination: &PhysicalRecoveryCoordination,
    receipt: crate::physical_runtime::PhysicalWorkSubmissionReceipt,
) -> Result<crate::physical_runtime::ReadyPhysicalWork, PhysicalRecoveryCleanupAdmissionDenial> {
    let identity = receipt.identity();
    let admitted = PhysicalWorkAdmission::admit_recovery(
        &coordination.submission,
        receipt,
        &coordination.admission,
    )
    .map_err(|denial| {
        PhysicalRecoveryCleanupAdmissionDenial::after_submission(
            PhysicalRecoveryCleanupAdmissionDenialKind::PreEffect(denial),
            true,
        )
    })?;
    match coordination.readiness.request(admitted) {
        Ok(ready) => Ok(ready),
        Err(denial) => {
            let cancelled = coordination.submission.cancel_before_dispatch(identity);
            Err(PhysicalRecoveryCleanupAdmissionDenial::after_submission(
                PhysicalRecoveryCleanupAdmissionDenialKind::PreEffect(denial),
                cancelled,
            ))
        }
    }
}

fn cancel(
    coordination: &PhysicalRecoveryCoordination,
    consumer: PhysicalWorkConsumerHandle,
) -> bool {
    coordination
        .submission
        .cancel_before_dispatch(consumer.identity())
}

fn after_cancel(
    coordination: &PhysicalRecoveryCoordination,
    consumer: PhysicalWorkConsumerHandle,
    kind: PhysicalRecoveryCleanupAdmissionDenialKind,
) -> PhysicalRecoveryCleanupAdmissionDenial {
    PhysicalRecoveryCleanupAdmissionDenial::after_submission(kind, cancel(coordination, consumer))
}

const fn request_kind() -> PhysicalRecoveryCleanupAdmissionDenialKind {
    PhysicalRecoveryCleanupAdmissionDenialKind::Request
}

const fn request_denial() -> PhysicalRecoveryCleanupAdmissionDenial {
    before_submission(request_kind())
}

const fn before_submission(
    kind: PhysicalRecoveryCleanupAdmissionDenialKind,
) -> PhysicalRecoveryCleanupAdmissionDenial {
    PhysicalRecoveryCleanupAdmissionDenial::before_submission(kind)
}
