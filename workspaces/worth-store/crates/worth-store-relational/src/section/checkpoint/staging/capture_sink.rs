//! Batches small permanent members without accumulating the checkpoint.
use super::{
    verify_key, MemberPlacement, RelationalCheckpointStaging, RelationalCheckpointStagingDenial,
    StageInput,
};
use crate::section::checkpoint::RelationalSectionCheckpointDenial as Denial;
use std::collections::BTreeMap;
use worth_execution::ExecutionImmutableBytes;
use worth_relational::facade::durability::{
    RelationalCheckpointMemberKind, RelationalCheckpointMemberRefusal,
    RelationalCheckpointMemberSink, RelationalDurableMemberLocator,
    RelationalNativeCheckpointCaptureDenial,
};
use worth_store::physical_runtime::{AnchoredRecordStagingSession, AnchoredRecords};

type Locator = RelationalDurableMemberLocator;
type StagingDenial = RelationalCheckpointStagingDenial;

/// Stages each member through one checkpoint's session and keeps the first
/// refusal, which the capture reports only as `MemberPlacement`.
pub(in crate::section::checkpoint) struct StagingCaptureSink<'staging, 'records, 'runtime> {
    staging: &'staging mut RelationalCheckpointStaging,
    records: &'records AnchoredRecords<'runtime>,
    refusal: Option<StagingDenial>,
    pending: BTreeMap<Locator, ExecutionImmutableBytes>,
    pending_bytes: u64,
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
            pending: BTreeMap::new(),
            pending_bytes: 0,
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

    fn enqueue(
        &mut self,
        locator: Locator,
        bytes: ExecutionImmutableBytes,
    ) -> Result<(), StagingDenial> {
        let length = bytes.len() as u64;
        if length != locator.length {
            return Err(StagingDenial::LengthMismatch);
        }
        if self.pending.contains_key(&locator) {
            return verify_key(locator, &bytes);
        }
        if self.pending.len() == AnchoredRecordStagingSession::MAX_BATCH_MEMBERS
            || length > AnchoredRecordStagingSession::MAX_BATCH_BYTES - self.pending_bytes
        {
            self.flush_pending()?;
        }
        if length > AnchoredRecordStagingSession::MAX_BATCH_BYTES {
            self.staging
                .stage_member(self.records, locator, bytes, None)?;
        } else {
            self.pending.insert(locator, bytes);
            self.pending_bytes += length;
        }
        Ok(())
    }

    fn flush_pending(&mut self) -> Result<(), StagingDenial> {
        self.pending_bytes = 0;
        let pending = std::mem::take(&mut self.pending);
        self.staging.stage_permanent_batch(self.records, pending)
    }

    fn remember_refusal(
        &mut self,
        result: Result<(), StagingDenial>,
    ) -> Result<(), RelationalCheckpointMemberRefusal> {
        result.map_err(|refusal| {
            self.refusal.get_or_insert(refusal);
            RelationalCheckpointMemberRefusal
        })
    }
}

impl RelationalCheckpointStaging {
    fn stage_permanent_batch(
        &mut self,
        records: &AnchoredRecords<'_>,
        pending: BTreeMap<Locator, ExecutionImmutableBytes>,
    ) -> Result<(), StagingDenial> {
        if pending.is_empty() {
            return Ok(());
        }
        self.session
            .verify_open(records)
            .map_err(StagingDenial::Store)?;
        let mut keys = Vec::with_capacity(pending.len());
        let mut chunks = Vec::with_capacity(pending.len());
        for (locator, bytes) in pending {
            if let StageInput::New(chunk) =
                self.prepare_member(locator, bytes, MemberPlacement::Permanent)?
            {
                keys.push(locator);
                chunks.push(chunk);
            }
        }
        if !chunks.is_empty() {
            let members = self
                .session
                .stage_batch(records, chunks, None)
                .map_err(StagingDenial::Store)?;
            for (locator, member) in keys.into_iter().zip(members) {
                self.remember(locator, MemberPlacement::Permanent, member);
            }
        }
        Ok(())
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
            RelationalCheckpointMemberKind::Permanent => self.enqueue(locator, bytes),
            RelationalCheckpointMemberKind::Isolated => self.flush_pending().and_then(|()| {
                self.staging
                    .stage_isolated_chunk(self.records, locator, bytes, None)
            }),
        };
        self.remember_refusal(staged)
    }

    fn flush(&mut self) -> Result<(), RelationalCheckpointMemberRefusal> {
        let staged = self.flush_pending();
        self.remember_refusal(staged)
    }
}
