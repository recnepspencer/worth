use crate::physical_runtime::{
    instance::{PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime},
    work::PhysicalWorkAdmissionAuthority,
    PhysicalDispatchRoute, PhysicalExecutorCommand, PhysicalExecutorCommandDenial,
    PhysicalWorkAdmission, PhysicalWorkIdentity, PhysicalWorkSubmissionReceipt, ReadyPhysicalWork,
    ResourceAdmittedPhysicalWork,
};

use super::{
    CanonicalRecordReadFailure, CanonicalRecordReadFailureEvidence, CanonicalRecordReadPort,
};

impl CanonicalRecordReadPort {
    pub(super) fn prepare_range_command(
        &self,
        runtime: &PhysicalStoreWorkRuntime,
        ready: ReadyPhysicalWork,
        identity: PhysicalWorkIdentity,
    ) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
        prepare_dispatched_command(
            runtime,
            &self.dispatch,
            (ready, PhysicalDispatchRoute::RecordRead),
            identity,
            PhysicalExecutorCommand::read,
        )
    }

    pub(super) fn prepare_metadata_command(
        &self,
        runtime: &PhysicalStoreWorkRuntime,
        ready: ReadyPhysicalWork,
        identity: PhysicalWorkIdentity,
    ) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
        prepare_dispatched_command(
            runtime,
            &self.dispatch,
            (ready, PhysicalDispatchRoute::RecordMetadata),
            identity,
            PhysicalExecutorCommand::metadata,
        )
    }
}

pub(super) fn admit_ready(
    runtime: &PhysicalStoreWorkRuntime,
    receipt: PhysicalWorkSubmissionReceipt,
    physical: &PhysicalWorkAdmissionAuthority,
) -> Result<(ReadyPhysicalWork, PhysicalWorkIdentity), CanonicalRecordReadFailureEvidence> {
    let identity = receipt.identity();
    let admitted =
        PhysicalWorkAdmission::admit(&runtime.submission, receipt, physical, &runtime.health)
            .map_err(CanonicalRecordReadFailure::PreEffect)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
    let ready = runtime
        .readiness
        .request(admitted)
        .map_err(CanonicalRecordReadFailure::PreEffect)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))?;
    Ok((ready, identity))
}

/// Rechecks that `ready` is current, dispatches it on its route and builds
/// its executor command.
pub(super) fn prepare_dispatched_command(
    runtime: &PhysicalStoreWorkRuntime,
    dispatch: &PhysicalDispatchAdmissionOwner,
    (ready, route): (ReadyPhysicalWork, PhysicalDispatchRoute),
    identity: PhysicalWorkIdentity,
    build: impl FnOnce(
        ResourceAdmittedPhysicalWork,
    ) -> Result<PhysicalExecutorCommand, PhysicalExecutorCommandDenial>,
) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
    PhysicalWorkAdmission::require_current(&runtime.submission, ready.intent(), &runtime.health)
        .map_err(CanonicalRecordReadFailure::PreEffect)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))?;
    let work = dispatch
        .admit(ready, route)
        .map_err(CanonicalRecordReadFailure::Dispatch)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))?;
    debug_assert_eq!(work.intent().identity(), identity);
    build(work)
        .map_err(CanonicalRecordReadFailure::Command)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))
}
