//! Scheduled writes of one sealed WAL v1 frame.
//!
//! These perform exactly the effects, checks and outcomes of the raw
//! scheduled append and new-file write. The only difference is the receipt
//! digest: it is the frame digest the encoder sealed over these bytes, not a
//! fresh hash of them (`artifact_write_payload`).
use worth_store_physical_format::wal_frame::EncodedWalFrameV1;

use super::artifact_write_payload::ArtifactWritePayload;
use super::{
    ArtifactAppendRange, ArtifactNewWriteRange, ArtifactTreeFile, ArtifactTreeMedia,
    ScheduledArtifactAppendOutcome, ScheduledArtifactNewWriteOutcome,
};
use crate::{BackendQueueExecutionAdaptation, BackendQueueExecutionPlanBinding};

impl ArtifactTreeMedia<'_> {
    /// Appends `frame` at the current EOF under one admitted scheduler plan,
    /// with no durability barrier, as `append_scheduled_artifact_exact_at`.
    pub fn append_scheduled_wal_frame_at(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactAppendRange,
        frame: &EncodedWalFrameV1,
        binding: BackendQueueExecutionPlanBinding,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> ScheduledArtifactAppendOutcome {
        self.append_scheduled_payload_at(
            artifact,
            range,
            ArtifactWritePayload::sealed_wal_frame(frame),
            binding,
            adaptation,
        )
    }

    /// Creates `artifact` holding exactly `frame` under one admitted
    /// scheduler plan, as `write_scheduled_new_exact`.
    pub fn write_scheduled_new_wal_frame(
        &self,
        artifact: &ArtifactTreeFile,
        range: ArtifactNewWriteRange,
        frame: &EncodedWalFrameV1,
        binding: BackendQueueExecutionPlanBinding,
        adaptation: BackendQueueExecutionAdaptation,
    ) -> ScheduledArtifactNewWriteOutcome {
        self.write_scheduled_new_payload(
            artifact,
            range,
            ArtifactWritePayload::sealed_wal_frame(frame),
            binding,
            adaptation,
        )
    }
}
