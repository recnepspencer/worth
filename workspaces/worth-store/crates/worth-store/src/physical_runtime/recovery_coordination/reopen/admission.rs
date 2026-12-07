use worth_proof::TransitionOutcome;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalReadWorkRequest, PhysicalWorkAdmission,
    PhysicalWorkConsumerHandle, PhysicalWorkScope, ResourceAdmittedPhysicalWork,
};

use super::super::PhysicalRecoveryFreshReopenDenialKind;
use crate::physical_runtime::recovery_coordination::PhysicalRecoveryCoordination;

pub(in crate::physical_runtime::recovery_coordination) fn admit(
    coordination: &PhysicalRecoveryCoordination,
    scope: PhysicalWorkScope,
) -> Result<ResourceAdmittedPhysicalWork, PhysicalRecoveryFreshReopenDenialKind> {
    let request = PhysicalReadWorkRequest::new(
        scope,
        coordination.bases[0].clone(),
        coordination.work_security,
    )
    .map_err(|_| PhysicalRecoveryFreshReopenDenialKind::Submission)?;
    let receipt = match coordination
        .submission
        .read_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => receipt,
        _ => return Err(PhysicalRecoveryFreshReopenDenialKind::Submission),
    };
    let admitted = PhysicalWorkAdmission::admit_recovery(
        &coordination.submission,
        receipt,
        &coordination.admission,
    )
    .map_err(PhysicalRecoveryFreshReopenDenialKind::PreEffect)?;
    let ready = match coordination.readiness.request(admitted) {
        Ok(ready) => ready,
        Err(denial) => return Err(PhysicalRecoveryFreshReopenDenialKind::PreEffect(denial)),
    };
    let consumer = ready.consumer_handle();
    PhysicalWorkAdmission::require_current_recovery(&coordination.submission, ready.intent())
        .map_err(|denial| {
            cancel_consumer(coordination, consumer);
            PhysicalRecoveryFreshReopenDenialKind::PreEffect(denial)
        })?;
    coordination
        .dispatch
        .admit(ready, PhysicalDispatchRoute::RecordRead)
        .map_err(|denial| {
            cancel_consumer(coordination, consumer);
            PhysicalRecoveryFreshReopenDenialKind::Dispatch(denial)
        })
}

fn cancel_consumer(
    coordination: &PhysicalRecoveryCoordination,
    consumer: PhysicalWorkConsumerHandle,
) {
    let _ = coordination
        .submission
        .cancel_before_dispatch(consumer.identity());
}
