//! Stages each Complete checkpoint member as the capture emits it.
use super::{RelationalCheckpointStaging, RelationalCheckpointStagingDenial};
use crate::section::checkpoint::RelationalSectionCheckpointDenial as Denial;
use worth_execution::ExecutionImmutableBytes;
use worth_relational::facade::durability::{
    RelationalCheckpointMemberKind, RelationalCheckpointMemberRefusal,
    RelationalCheckpointMemberSink, RelationalDurableMemberLocator,
    RelationalNativeCheckpointCaptureDenial,
};
use worth_store::physical_runtime::AnchoredRecords;

/// Stages each member through one checkpoint's session and keeps the first
/// refusal, which the capture reports only as `MemberPlacement`.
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
                Denial::Capture(RelationalNativeCheckpointCaptureDenial::MemberPlacement),
                Some(refusal),
            ) => Denial::Staging(refusal),
            (denial, _) => denial,
        }
    }
}

impl RelationalCheckpointMemberSink for StagingCaptureSink<'_, '_, '_> {
    fn place(
        &mut self,
        kind: RelationalCheckpointMemberKind,
        locator: RelationalDurableMemberLocator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), RelationalCheckpointMemberRefusal> {
        let staged = match kind {
            RelationalCheckpointMemberKind::Permanent => self
                .staging
                .stage_member(self.records, locator, bytes, None)
                .map(drop),
            RelationalCheckpointMemberKind::Isolated => {
                self.staging
                    .stage_isolated_chunk(self.records, locator, bytes, None)
            }
        };
        staged.map_err(|refusal| {
            self.refusal.get_or_insert(refusal);
            RelationalCheckpointMemberRefusal
        })
    }
}
