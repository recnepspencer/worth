//! Bind a native change checkpoint to one Home and an admitted whole-product read.
use super::*;
use worth_runtime_bridge::facade::{
    BridgeChangeStreamPage, BridgeLiveResumeBasis, BridgeLiveTouchDenial, BridgeLiveTouchScope,
};
use worth_runtime_world::facade::RuntimeWorldOwnerIdentity;

#[derive(Debug)]
pub enum WorthQueryChangeStreamDenial {
    DisclosureInsufficient,
    CheckpointUnavailable,
    Read(worth_relational::facade::transactions::RelationalExecutionDenialCause),
}

worth_query_admission::query_denial_report!(
    WorthQueryChangeStreamDenial,
    "query.execution.change_stream", "The change stream could not be resumed.",
    match {
        Self::DisclosureInsufficient => (Authorization),
        Self::CheckpointUnavailable => (Conflict),
        Self::Read(cause) => (from cause),
    }
);

use WorthQueryChangeStreamDenial as StreamDenial;

/// Descriptive checkpoint of a Home's exact native frontier. Directory Homes
/// readmit their own checkpoint after reopen, under a fresh branch read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WorthQueryChangeCheckpoint {
    owner: RuntimeWorldOwnerIdentity,
    basis: BridgeLiveResumeBasis,
}

/// An exact bounded page of first-parent publication coordinates.
pub struct WorthQueryChangeStreamPage {
    changes: Option<BridgeChangeStreamPage>,
    checkpoint: WorthQueryChangeCheckpoint,
}

impl WorthQueryChangeStreamPage {
    pub fn checkpoint(&self) -> WorthQueryChangeCheckpoint {
        self.checkpoint
    }

    pub fn commits(
        &self,
    ) -> impl ExactSizeIterator<Item = worth_relational::facade::history::CommitId> + '_ {
        self.changes
            .as_ref()
            .map_or(&[][..], |page| page.changes())
            .iter()
            .map(|change| change.commit)
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn open_mainline_change_stream(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        disclosure: &WorthQueryAdmittedDisclosure,
        head: &ProductBranchObservation,
        after: Option<WorthQueryChangeCheckpoint>,
    ) -> Result<WorthQueryChangeStreamPage, StreamDenial> {
        if !disclosure.0.is_whole() {
            return Err(StreamDenial::DisclosureInsufficient);
        }
        let owner = head.owner_identity();
        let commit = head
            .basis()
            .relational_basis()
            .observation()
            .commit_id()
            .ok_or(StreamDenial::CheckpointUnavailable)?;
        let bridge = self.inner.runtime.bridge_ref().ordinary();
        let (changes, basis) = if let Some(after) = after {
            let same_owner = match owner.durable() {
                Some(durable) => after.owner.durable() == Some(durable),
                None => owner == after.owner,
            };
            if !same_owner {
                return Err(StreamDenial::CheckpointUnavailable);
            }
            let changes = bridge
                .open_change_stream(
                    execution,
                    after.basis,
                    commit,
                    BridgeLiveTouchScope::WholeBranch,
                )
                .map_err(stream_denial)?;
            let basis = changes.checkpoint();
            (Some(changes), basis)
        } else {
            let position = bridge.touch_position_of(commit).map_err(stream_denial)?;
            (None, BridgeLiveResumeBasis { commit, position })
        };
        Ok(WorthQueryChangeStreamPage {
            changes,
            checkpoint: WorthQueryChangeCheckpoint { owner, basis },
        })
    }
}

fn stream_denial(cause: BridgeLiveTouchDenial) -> StreamDenial {
    match cause {
        BridgeLiveTouchDenial::Native(cause) => StreamDenial::Read(cause),
        _ => StreamDenial::CheckpointUnavailable,
    }
}
