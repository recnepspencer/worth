//! Background extent writes: compaction, blob ingest, movement and reclaim.
//!
//! Each writes one frame into an unreached extent allocation on its own
//! background route. The executor's fair gate paces it against foreground
//! work; admission here neither reserves capacity nor refuses for pressure.
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::{
    CanonicalRecordMutationFailure, CanonicalRecordMutationPort, PreparedCanonicalRecordMutation,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalExecutorCommand, PhysicalWorkScope,
    RecordPublicationStage,
};

impl CanonicalRecordMutationPort {
    /// Prepares one `family` frame write into an extent arena allocation.
    pub(in crate::physical_runtime::record_serving) fn prepare_background_extent_artifact(
        &self,
        family: PhysicalBackgroundFamily,
        stage: RecordPublicationStage,
        coordinate: RecordFrameCoordinate,
        payload: &[u8],
        allocation: super::super::arena::UnreachedExtentAllocation,
    ) -> Result<PreparedCanonicalRecordMutation, CanonicalRecordMutationFailure> {
        if !matches!(
            coordinate.artifact(),
            RecordArtifactFile::ExtentArena { .. }
        ) {
            return Err(CanonicalRecordMutationFailure::submission_rejected());
        }
        let runtime = self.runtime()?;
        let ready = self.request_ready(
            &runtime,
            stage,
            PhysicalWorkScope::one(coordinate),
            ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
        )?;
        let identity = ready.intent().identity();
        let work =
            self.dispatch_ready(&runtime, ready, PhysicalDispatchRoute::Background(family))?;
        let command = PhysicalExecutorCommand::new_artifact_in_extent(work, payload, allocation)
            .map_err(|failure| CanonicalRecordMutationFailure::command(identity, failure))?;
        Ok(self.prepared(
            command,
            crate::physical_runtime::PhysicalWorkRecoveryTarget::Range(coordinate),
        ))
    }
}
