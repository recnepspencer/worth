use worth_store_physical_format::RecordFrameCoordinate;

use crate::physical_runtime::{
    instance::PhysicalStoreWorkRuntime, work::PhysicalWorkAdmissionAuthority,
    PhysicalExecutorCommand, PhysicalExecutorCommandDenial, PhysicalSchedulerDemand,
    PhysicalWorkAdmission, PhysicalWorkIdentity, PhysicalWorkSubmissionReceipt, ReadyPhysicalWork,
    ResourceAdmittedPhysicalWork,
};
#[cfg(feature = "certification-test-authority")]
use worth_store_io_scheduler::{
    IoSchedulerBackendCapabilityAdmission, SecureIoOperation, SecureIoPreservationDenial,
    SecureIoPreservationReceipt, SecureIoPreservationRequest,
};

use super::{
    CanonicalRecordReadFailure, CanonicalRecordReadFailureEvidence, CanonicalRecordReadPort,
};

pub(super) enum RangeSchedulerRoute<'route, 'grant> {
    Ordinary {
        lifetimes: std::marker::PhantomData<(&'route (), &'grant ())>,
    },
    #[cfg(feature = "certification-test-authority")]
    Prefetch(&'route worth_store_buffer_pool::PrefetchResidencyGrant),
    #[cfg(feature = "certification-test-authority")]
    ReadAhead(&'route worth_store_buffer_pool::ReadAheadFrameGrant<'grant, 'route>),
}

impl<'route, 'grant> RangeSchedulerRoute<'route, 'grant> {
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
}

impl CanonicalRecordReadPort {
    pub(super) fn prepare_range_command<'route, 'grant>(
        &self,
        runtime: &PhysicalStoreWorkRuntime,
        ready: ReadyPhysicalWork,
        identity: PhysicalWorkIdentity,
        coordinate: RecordFrameCoordinate,
        route: RangeSchedulerRoute<'route, 'grant>,
    ) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
        let (reservation, backend) = self
            .scheduler
            .record_read(
                self.record.scheduler_security(),
                u64::from(coordinate.length()),
            )
            .map_err(CanonicalRecordReadFailure::SchedulerReservation)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
        let demand = match route {
            RangeSchedulerRoute::Ordinary { .. } => {
                PhysicalSchedulerDemand::foreground(ready, reservation, None)
            }
            #[cfg(feature = "certification-test-authority")]
            RangeSchedulerRoute::Prefetch(grant) => {
                let secure_io = self
                    .admit_speculative_read_secure_io(&backend)
                    .map_err(CanonicalRecordReadFailure::SecureIo)
                    .map_err(|failure| {
                        CanonicalRecordReadFailureEvidence::during_work(failure, identity)
                    })?;
                PhysicalSchedulerDemand::residency_prefetch(ready, grant, reservation, secure_io)
            }
            #[cfg(feature = "certification-test-authority")]
            RangeSchedulerRoute::ReadAhead(grant) => {
                let secure_io = self
                    .admit_speculative_read_secure_io(&backend)
                    .map_err(CanonicalRecordReadFailure::SecureIo)
                    .map_err(|failure| {
                        CanonicalRecordReadFailureEvidence::during_work(failure, identity)
                    })?;
                PhysicalSchedulerDemand::residency_read_ahead(ready, grant, reservation, secure_io)
            }
        }
        .map_err(CanonicalRecordReadFailure::Scheduler)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))?;
        prepare_command(
            runtime,
            self.scheduler.effects(),
            demand,
            identity,
            backend,
            PhysicalExecutorCommand::read,
        )
    }

    #[cfg(feature = "certification-test-authority")]
    fn admit_speculative_read_secure_io(
        &self,
        backend: &IoSchedulerBackendCapabilityAdmission,
    ) -> Result<SecureIoPreservationReceipt, SecureIoPreservationDenial> {
        worth_store_io_scheduler::admit_secure_io_scope_for_scheduler(
            SecureIoPreservationRequest::new(
                SecureIoOperation::ReadAhead,
                self.record.scheduler_security(),
                backend,
            ),
        )
    }

    pub(super) fn prepare_metadata_command(
        &self,
        runtime: &PhysicalStoreWorkRuntime,
        ready: ReadyPhysicalWork,
        identity: PhysicalWorkIdentity,
    ) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
        let (reservation, backend) = self
            .scheduler
            .record_metadata(self.record.scheduler_security())
            .map_err(CanonicalRecordReadFailure::SchedulerReservation)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
        let demand = PhysicalSchedulerDemand::foreground(ready, reservation, None)
            .map_err(CanonicalRecordReadFailure::Scheduler)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
        prepare_command(
            runtime,
            self.scheduler.effects(),
            demand,
            identity,
            backend,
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

fn prepare_command(
    runtime: &PhysicalStoreWorkRuntime,
    effects: &crate::physical_runtime::work::PhysicalEffectAdmission,
    demand: PhysicalSchedulerDemand,
    identity: PhysicalWorkIdentity,
    backend: worth_store_io_scheduler::IoSchedulerBackendCapabilityAdmission,
    build: impl FnOnce(
        ResourceAdmittedPhysicalWork,
    ) -> Result<PhysicalExecutorCommand, PhysicalExecutorCommandDenial>,
) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
    let policy = super::super::record_queue_policy::admit_record_queue_policy(demand.queue_work());
    prepare_admitted_command(runtime, effects, identity, (demand, backend, policy), build)
}

pub(super) fn prepare_admitted_command(
    runtime: &PhysicalStoreWorkRuntime,
    effects: &crate::physical_runtime::work::PhysicalEffectAdmission,
    identity: PhysicalWorkIdentity,
    admission: (
        PhysicalSchedulerDemand,
        worth_store_io_scheduler::IoSchedulerBackendCapabilityAdmission,
        worth_foundational::FoundationalPolicyAdmissionReceipt,
    ),
    build: impl FnOnce(
        ResourceAdmittedPhysicalWork,
    ) -> Result<PhysicalExecutorCommand, PhysicalExecutorCommandDenial>,
) -> Result<PhysicalExecutorCommand, CanonicalRecordReadFailureEvidence> {
    let (demand, backend, policy) = admission;
    PhysicalWorkAdmission::require_current(&runtime.submission, demand.intent(), &runtime.health)
        .map_err(CanonicalRecordReadFailure::PreEffect)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))?;
    let work =
        crate::physical_runtime::PhysicalWorkScheduler::admit(effects, demand, &backend, policy)
            .map_err(CanonicalRecordReadFailure::Scheduler)
            .map_err(|failure| {
                CanonicalRecordReadFailureEvidence::during_work(failure, identity)
            })?;
    debug_assert_eq!(work.intent().identity(), identity);
    build(work)
        .map_err(CanonicalRecordReadFailure::Command)
        .map_err(|failure| CanonicalRecordReadFailureEvidence::during_work(failure, identity))
}
