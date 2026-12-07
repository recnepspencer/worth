use worth_store_physical_format::RecordFrameCoordinate;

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

/// The residency authority a range read carries: none for an ordinary
/// read, or the pool grant that funds a speculative one.
pub(super) enum RangeReadResidency<'route, 'grant> {
    Ordinary {
        lifetimes: std::marker::PhantomData<(&'route (), &'grant ())>,
    },
    #[cfg(feature = "certification-test-authority")]
    Prefetch(&'route worth_store_buffer_pool::PrefetchResidencyGrant),
    #[cfg(feature = "certification-test-authority")]
    ReadAhead(&'route worth_store_buffer_pool::ReadAheadFrameGrant<'grant, 'route>),
}

impl<'route, 'grant> RangeReadResidency<'route, 'grant> {
    pub(super) const fn ordinary() -> Self {
        Self::Ordinary {
            lifetimes: std::marker::PhantomData,
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) const fn prefetch(
        grant: &'route worth_store_buffer_pool::PrefetchResidencyGrant,
    ) -> Self {
        Self::Prefetch(grant)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) const fn read_ahead(
        grant: &'route worth_store_buffer_pool::ReadAheadFrameGrant<'grant, 'route>,
    ) -> Self {
        Self::ReadAhead(grant)
    }

    /// Refuses a speculative grant that names another store or frame than
    /// the ready read it would fund.
    fn require_matches(
        &self,
        ready: &ReadyPhysicalWork,
        coordinate: RecordFrameCoordinate,
    ) -> Result<(), crate::physical_runtime::PhysicalDispatchDenial> {
        #[cfg(feature = "certification-test-authority")]
        {
            use worth_store_buffer_pool::{
                BufferPoolQueueDeclarationContext, BufferPoolQueueGroupingScope,
                BufferPoolReadQueueExecutionDeclaration as Declaration,
            };
            let intent = ready.intent();
            let resources = intent.resources();
            let context = BufferPoolQueueDeclarationContext::new(
                BufferPoolQueueGroupingScope::new(intent.custody_scope()),
                resources.flush_epoch(),
                resources
                    .queue_shape()
                    .with_read_ahead_windows(1)
                    .with_cache_residency_hints(1),
            );
            let declaration = match self {
                Self::Ordinary { .. } => return Ok(()),
                Self::Prefetch(grant) => Declaration::prefetch(grant, context),
                Self::ReadAhead(grant) => Declaration::read_ahead(grant, context),
            };
            if declaration.store() != intent.identity().store() || declaration.frame() != coordinate
            {
                return Err(crate::physical_runtime::PhysicalDispatchDenial::ResidencyWorkMismatch);
            }
        }
        let _ = (ready, coordinate);
        Ok(())
    }
}

impl CanonicalRecordReadPort {
    pub(super) fn prepare_range_command(
        &self,
        runtime: &PhysicalStoreWorkRuntime,
        ready: ReadyPhysicalWork,
        identity: PhysicalWorkIdentity,
        coordinate: RecordFrameCoordinate,
        residency: RangeReadResidency<'_, '_>,
    ) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
        residency
            .require_matches(&ready, coordinate)
            .map_err(CanonicalRecordReadFailure::Dispatch)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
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
