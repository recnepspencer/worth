//! A capture's isolated chunks, staged the moment the capture encodes them.
use super::{RelationalCheckpointStaging, RelationalCheckpointStagingDenial};
use crate::section::checkpoint::RelationalSectionCheckpointDenial as Denial;
use worth_execution::ExecutionImmutableBytes;
use worth_relational::facade::durability::{
    RelationalDurableMemberLocator, RelationalIsolatedMemberRefusal, RelationalIsolatedMemberSink,
    RelationalNativeCheckpointCaptureDenial,
};
use worth_store::physical_runtime::AnchoredRecords;

/// Stages each chunk through one checkpoint's session and keeps the first
/// refusal, which the capture reports only as `IsolatedMemberPlacement`.
pub(in crate::section::checkpoint) struct StagingCaptureSink<'staging, 'records, 'runtime> {
    staging: &'staging mut RelationalCheckpointStaging,
    records: &'records AnchoredRecords<'runtime>,
    refusal: Option<RelationalCheckpointStagingDenial>,
}

impl RelationalCheckpointStaging {
    pub(in crate::section::checkpoint) fn capture_sink<'staging, 'records, 'runtime>(
        &'staging mut self,
        records: &'records AnchoredRecords<'runtime>,
    ) -> StagingCaptureSink<'staging, 'records, 'runtime> {
        StagingCaptureSink {
            staging: self,
            records,
            refusal: None,
        }
    }
}

impl StagingCaptureSink<'_, '_, '_> {
    /// A capture refused for placement reports the session's own cause.
    pub(in crate::section::checkpoint) fn attribute(self, denial: Denial) -> Denial {
        match (denial, self.refusal) {
            (
                Denial::Capture(RelationalNativeCheckpointCaptureDenial::IsolatedMemberPlacement),
                Some(refusal),
            ) => Denial::Staging(refusal),
            (denial, _) => denial,
        }
    }
}

impl RelationalIsolatedMemberSink for StagingCaptureSink<'_, '_, '_> {
    fn place(
        &mut self,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), RelationalIsolatedMemberRefusal> {
        self.staging
            .stage_isolated_chunk(self.records, locator, bytes, None)
            .map_err(|refusal| {
                self.refusal.get_or_insert(refusal);
                RelationalIsolatedMemberRefusal
            })
    }
}
