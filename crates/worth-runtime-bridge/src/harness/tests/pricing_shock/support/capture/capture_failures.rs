use super::*;

use crate::adapter::{
    CommittedPatchSource, RelationalBridgeSourceError, RelationalBridgeSourceErrorTag,
    RelationalCommittedPatchRequest, SnapshotReadSource, TruthBranchHeadSource,
};
use crate::facade::{
    BridgeCommittedPatchEnvelope, BridgeCommittedPatchItem, BridgeSnapshotReadError,
    SnapshotReadPacket, SnapshotReadPacketResult, TruthBranchIdentity, TruthCommitIdentity,
    TruthSnapshotIdentity, TruthSnapshotReader,
};
use crate::input::envelope::BridgeCommittedPatchEnvelopeIdentity;
use worth_execution::ExecutionRequest;

#[derive(Clone)]
pub(in crate::harness::tests::pricing_shock) enum PricingFault {
    PatchItems(TruthCommitIdentity, Vec<BridgeCommittedPatchItem>),
    CommitSnapshot(TruthCommitIdentity, TruthSnapshotIdentity),
    SwapHead(TruthBranchIdentity, TruthBranchIdentity),
    MissingHead(TruthBranchIdentity, String),
    UnavailableSnapshot(TruthSnapshotIdentity),
    SwapSnapshotContents(TruthSnapshotIdentity, TruthSnapshotIdentity),
}

#[derive(Clone)]
pub(in crate::harness::tests::pricing_shock::support) struct PricingFaultSource<S>(
    pub S,
    pub PricingFault,
);

impl<S: CommittedPatchSource> CommittedPatchSource for PricingFaultSource<S> {
    fn load_committed_patch(
        &self,
        request: RelationalCommittedPatchRequest,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<BridgeCommittedPatchEnvelope, RelationalBridgeSourceError> {
        let original = self.0.load_committed_patch(request, execution)?;
        let (snapshot, items) = match &self.1 {
            PricingFault::CommitSnapshot(commit, replacement)
                if commit == original.commit_identity() =>
            {
                (
                    replacement.clone(),
                    original.patch_body().canonical_items().to_vec(),
                )
            }
            PricingFault::PatchItems(commit, replacement)
                if commit == original.commit_identity() =>
            {
                (original.snapshot_identity().clone(), replacement.clone())
            }
            _ => return Ok(original),
        };

        Ok(BridgeCommittedPatchEnvelope::new(
            BridgeCommittedPatchEnvelopeIdentity::new_with_metadata(
                original.producer_metadata().clone(),
                original.commit_identity().clone(),
                original.patch_identity().clone(),
                snapshot,
                original.branch_identity().clone(),
            ),
            items,
        )
        .expect("a fault only alters the selected committed envelope component"))
    }
}

impl<S: TruthBranchHeadSource> TruthBranchHeadSource for PricingFaultSource<S> {
    fn load_branch_head_patch(
        &self,
        request: &TruthBranchIdentity,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<BridgeCommittedPatchEnvelope, RelationalBridgeSourceError> {
        let original = self.0.load_branch_head_patch(request, execution)?;
        match &self.1 {
            PricingFault::SwapHead(branch, other) if branch == request => {
                self.0.load_branch_head_patch(other, execution)
            }
            PricingFault::MissingHead(branch, commit) if branch == request => {
                Err(RelationalBridgeSourceError::new(
                    RelationalBridgeSourceErrorTag::ExternalSourceFailure,
                    format!("no committed envelope for branch-head commit {commit}"),
                ))
            }
            _ => Ok(original),
        }
    }
}

impl<S: SnapshotReadSource> SnapshotReadSource for PricingFaultSource<S> {
    fn open_snapshot(
        &self,
        request: &TruthSnapshotIdentity,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn TruthSnapshotReader>, RelationalBridgeSourceError> {
        let original = self.0.open_snapshot(request, execution)?;
        match &self.1 {
            PricingFault::UnavailableSnapshot(snapshot) if snapshot == request => {
                Err(RelationalBridgeSourceError::new(
                    RelationalBridgeSourceErrorTag::ExternalSourceFailure,
                    "injected retained pricing snapshot unavailability",
                ))
            }
            PricingFault::SwapSnapshotContents(snapshot, replacement) if snapshot == request => {
                Ok(Box::new(MislabelledSnapshot {
                    identity: snapshot.clone(),
                    contents: self.0.open_snapshot(replacement, execution)?,
                }))
            }
            _ => Ok(original),
        }
    }
}

struct MislabelledSnapshot {
    identity: TruthSnapshotIdentity,
    contents: Box<dyn TruthSnapshotReader>,
}

impl TruthSnapshotReader for MislabelledSnapshot {
    fn snapshot_identity(&self) -> TruthSnapshotIdentity {
        self.identity.clone()
    }

    fn read_packet(
        &self,
        packet: &SnapshotReadPacket,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<SnapshotReadPacketResult, BridgeSnapshotReadError> {
        let result = self.contents.read_packet(packet, execution)?;
        Ok(SnapshotReadPacketResult::new(
            self.identity.clone(),
            result.records().to_vec(),
        ))
    }
}
