//! Background record reads: diagnostic scrub and reconstructive rebuild.
//!
//! Each runs the ordinary submission, readiness and settlement chain on its
//! own background route, so the executor's fair gate paces it against
//! foreground reads instead of a reservation refusing it.
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::{
    dispatch_preparation::{admit_ready, prepare_dispatched_command},
    CanonicalRecordReadFailure as Failure, CanonicalRecordReadFailureEvidence as Evidence,
    CanonicalRecordReadPort, PreparedCanonicalMetadataRead, PreparedCanonicalRecordRead,
    RecordReadPartition,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalExecutorCommand,
    PhysicalMetadataReadWorkRequest, PhysicalReadWorkRequest, PhysicalWorkScope,
};

impl CanonicalRecordReadPort {
    pub(in crate::physical_runtime::record_serving) fn for_diagnostic_scrub(mut self) -> Self {
        self.rebuild = None;
        self.diagnostic_scrub = true;
        self
    }

    /// Prepares one range read of `family` background work.
    pub(super) fn prepare_background_range(
        &self,
        coordinate: RecordFrameCoordinate,
        partition: RecordReadPartition,
        family: PhysicalBackgroundFamily,
    ) -> Result<PreparedCanonicalRecordRead, Evidence> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or_else(|| Evidence::before_work(Failure::RuntimeReleased))?;
        let request = PhysicalReadWorkRequest::new(
            PhysicalWorkScope::one(coordinate),
            self.record.read_basis(partition),
            self.record.security(),
        )
        .expect("background record coordinates carry admitted read and security bases");
        let receipt = match self.submission.submit(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => return Err(Evidence::before_work(Failure::SubmissionRejected)),
        };
        let (ready, identity) = admit_ready(&runtime, receipt, &self.physical)?;
        let command = prepare_dispatched_command(
            &runtime,
            &self.dispatch,
            (ready, PhysicalDispatchRoute::Background(family)),
            identity,
            PhysicalExecutorCommand::read,
        )?;
        Ok(PreparedCanonicalRecordRead::new(
            self.execution.clone(),
            command,
            identity,
            self.execution.bind_projection_failure(),
        ))
    }

    /// Prepares one metadata read of `family` background work.
    pub(super) fn prepare_background_metadata(
        &self,
        artifact: RecordArtifactFile,
        partition: RecordReadPartition,
        family: PhysicalBackgroundFamily,
    ) -> Result<PreparedCanonicalMetadataRead, Evidence> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or_else(|| Evidence::before_work(Failure::RuntimeReleased))?;
        let request = PhysicalMetadataReadWorkRequest::new(
            artifact,
            self.record.read_basis(partition),
            self.record.security(),
        )
        .expect("background metadata carries admitted read and security bases");
        let receipt = match self.submission.submit_metadata(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => return Err(Evidence::before_work(Failure::SubmissionRejected)),
        };
        let (ready, identity) = admit_ready(&runtime, receipt, &self.physical)?;
        let command = prepare_dispatched_command(
            &runtime,
            &self.dispatch,
            (ready, PhysicalDispatchRoute::Background(family)),
            identity,
            PhysicalExecutorCommand::metadata,
        )?;
        Ok(PreparedCanonicalMetadataRead::new(
            self.execution.clone(),
            command,
            identity,
            self.execution.bind_projection_failure(),
        ))
    }
}
