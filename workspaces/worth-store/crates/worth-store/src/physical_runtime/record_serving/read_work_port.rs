use std::sync::{Arc, Weak};

use worth_proof::TransitionOutcome;
use worth_store_physical_backend::ArtifactTreeFailure;
use worth_store_physical_format::RecordFrameCoordinate;

use crate::physical_runtime::{
    instance::{PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime},
    work::PhysicalWorkAdmissionAuthority,
    PhysicalDispatchDenial, PhysicalExecutorCommandDenial, PhysicalMetadataReadWorkRequest,
    PhysicalReadSubmission, PhysicalReadWorkRequest, PhysicalWorkExecution, PhysicalWorkIdentity,
    PhysicalWorkPreEffectDenial, PhysicalWorkScope,
};

use super::{
    PreparedCanonicalMetadataRead, PreparedCanonicalRecordRead, RecordReadPartition,
    RecordWorkAdmission,
};

mod cache_permit;
mod diagnostic;
mod dispatch_preparation;
mod inspection;
mod rebuild;
pub use inspection::PhysicalIntegrityScrubReadDeferral;

use dispatch_preparation::{admit_ready, RangeReadResidency};

#[derive(Clone)]
pub(in crate::physical_runtime) struct CanonicalRecordReadPort {
    runtime: Weak<PhysicalStoreWorkRuntime>,
    execution: PhysicalWorkExecution,
    submission: PhysicalReadSubmission,
    physical: PhysicalWorkAdmissionAuthority,
    dispatch: PhysicalDispatchAdmissionOwner,
    record: Arc<RecordWorkAdmission>,
    rebuild: Option<super::RebuildReadShape>,
    diagnostic_scrub: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum CanonicalRecordReadFailure {
    RuntimeReleased,
    InvalidCoordinate,
    SubmissionRejected,
    PreEffect(PhysicalWorkPreEffectDenial),
    Dispatch(PhysicalDispatchDenial),
    Command(PhysicalExecutorCommandDenial),
    Backend(ArtifactTreeFailure),
    Terminal(crate::physical_runtime::PhysicalWorkTerminalCause),
    CompletionContradicted,
    SettlementMismatch,
}

impl CanonicalRecordReadFailure {
    pub(in crate::physical_runtime::record_serving) const fn work_denial(
        self,
    ) -> Option<super::RecordReadWorkDenial> {
        let denial = match self {
            Self::RuntimeReleased => super::RecordReadWorkDenial::RuntimeReleased,
            Self::InvalidCoordinate => super::RecordReadWorkDenial::InvalidCoordinate,
            Self::SubmissionRejected => super::RecordReadWorkDenial::SubmissionRejected,
            Self::PreEffect(_) => super::RecordReadWorkDenial::AdmissionRejected,
            Self::Dispatch(_) => super::RecordReadWorkDenial::DispatchRefused,
            Self::Command(_) => super::RecordReadWorkDenial::CommandRejected,
            Self::Backend(_) | Self::Terminal(_) => return None,
            Self::CompletionContradicted => super::RecordReadWorkDenial::CompletionContradicted,
            Self::SettlementMismatch => super::RecordReadWorkDenial::SettlementMismatch,
        };
        Some(denial)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct CanonicalRecordReadFailureEvidence {
    failure: CanonicalRecordReadFailure,
    identity: Option<PhysicalWorkIdentity>,
}

impl CanonicalRecordReadFailureEvidence {
    const fn before_work(failure: CanonicalRecordReadFailure) -> Self {
        Self {
            failure,
            identity: None,
        }
    }

    pub(in crate::physical_runtime::record_serving) const fn during_work(
        failure: CanonicalRecordReadFailure,
        identity: PhysicalWorkIdentity,
    ) -> Self {
        Self {
            failure,
            identity: Some(identity),
        }
    }

    pub(in crate::physical_runtime) const fn failure(self) -> CanonicalRecordReadFailure {
        self.failure
    }

    pub(in crate::physical_runtime) const fn identity(self) -> Option<PhysicalWorkIdentity> {
        self.identity
    }
}

impl CanonicalRecordReadPort {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<PhysicalStoreWorkRuntime>,
        generation: crate::physical_runtime::LifecycleGeneration,
        physical: PhysicalWorkAdmissionAuthority,
        dispatch: PhysicalDispatchAdmissionOwner,
        record: Arc<RecordWorkAdmission>,
    ) -> Self {
        Self {
            runtime: Arc::downgrade(runtime),
            execution: PhysicalStoreWorkRuntime::execution(runtime, generation),
            submission: runtime.submission.read_submission(),
            physical,
            dispatch,
            record,
            rebuild: None,
            diagnostic_scrub: false,
        }
    }

    pub(in crate::physical_runtime) fn prepare(
        &self,
        coordinate: RecordFrameCoordinate,
        partition: RecordReadPartition,
    ) -> Result<PreparedCanonicalRecordRead, CanonicalRecordReadFailureEvidence> {
        if let Some(family) = self.background_family() {
            return self.prepare_background_range(coordinate, partition, family);
        }
        self.prepare_range(coordinate, partition, RangeReadResidency::ordinary())
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn prepare_prefetch(
        &self,
        grant: &worth_store_buffer_pool::PrefetchResidencyGrant,
        partition: RecordReadPartition,
    ) -> Result<PreparedCanonicalRecordRead, CanonicalRecordReadFailureEvidence> {
        self.prepare_range(
            grant.frame().coordinate(),
            partition,
            RangeReadResidency::prefetch(grant),
        )
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn prepare_read_ahead(
        &self,
        grant: &worth_store_buffer_pool::ReadAheadFrameGrant<'_, '_>,
        partition: RecordReadPartition,
    ) -> Result<PreparedCanonicalRecordRead, CanonicalRecordReadFailureEvidence> {
        self.prepare_range(
            grant.frame().coordinate(),
            partition,
            RangeReadResidency::read_ahead(grant),
        )
    }

    fn prepare_range<'route, 'grant>(
        &self,
        coordinate: RecordFrameCoordinate,
        partition: RecordReadPartition,
        residency: RangeReadResidency<'route, 'grant>,
    ) -> Result<PreparedCanonicalRecordRead, CanonicalRecordReadFailureEvidence> {
        let runtime = self.runtime.upgrade().ok_or_else(|| {
            CanonicalRecordReadFailureEvidence::before_work(
                CanonicalRecordReadFailure::RuntimeReleased,
            )
        })?;
        let request = PhysicalReadWorkRequest::new(
            PhysicalWorkScope::one(coordinate),
            self.record.read_basis(partition),
            self.record.custody(),
        )
        .expect("record coordinates, read basis, and security are admitted together");
        let receipt = match self.submission.submit(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => {
                return Err(CanonicalRecordReadFailureEvidence::before_work(
                    CanonicalRecordReadFailure::SubmissionRejected,
                ))
            }
        };
        let (ready, identity) = admit_ready(&runtime, receipt, &self.physical)?;
        let command =
            self.prepare_range_command(&runtime, ready, identity, coordinate, residency)?;
        drop(runtime);
        Ok(PreparedCanonicalRecordRead::new(
            self.execution.clone(),
            command,
            identity,
            self.execution.bind_projection_failure(),
        ))
    }

    pub(in crate::physical_runtime) fn file_length(
        &self,
        artifact: worth_store_physical_format::RecordArtifactFile,
        partition: RecordReadPartition,
    ) -> Result<
        (
            u64,
            PhysicalWorkIdentity,
            crate::physical_runtime::instance::PhysicalProjectionFailureCapability,
        ),
        CanonicalRecordReadFailureEvidence,
    > {
        self.prepare_metadata(artifact, partition)?.execute()
    }

    fn prepare_metadata(
        &self,
        artifact: worth_store_physical_format::RecordArtifactFile,
        partition: RecordReadPartition,
    ) -> Result<PreparedCanonicalMetadataRead, CanonicalRecordReadFailureEvidence> {
        if let Some(family) = self.background_family() {
            return self.prepare_background_metadata(artifact, partition, family);
        }
        let runtime = self.runtime.upgrade().ok_or_else(|| {
            CanonicalRecordReadFailureEvidence::before_work(
                CanonicalRecordReadFailure::RuntimeReleased,
            )
        })?;
        let request = PhysicalMetadataReadWorkRequest::new(
            artifact,
            self.record.read_basis(partition),
            self.record.custody(),
        )
        .expect("record artifact metadata, read basis, and security are admitted together");
        let receipt = match self.submission.submit_metadata(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => {
                return Err(CanonicalRecordReadFailureEvidence::before_work(
                    CanonicalRecordReadFailure::SubmissionRejected,
                ))
            }
        };
        let (ready, identity) = admit_ready(&runtime, receipt, &self.physical)?;
        let command = self.prepare_metadata_command(&runtime, ready, identity)?;
        Ok(PreparedCanonicalMetadataRead::new(
            self.execution.clone(),
            command,
            identity,
            self.execution.bind_projection_failure(),
        ))
    }
}
