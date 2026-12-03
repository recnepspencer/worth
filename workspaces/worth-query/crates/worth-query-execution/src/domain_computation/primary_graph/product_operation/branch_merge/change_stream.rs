//! Bind a native change checkpoint to one Home and an admitted whole-product read.
use super::*;
use worth_runtime_bridge::facade::{
    BridgeChangeCheckpoint, BridgeChangeStreamPage, BridgeLiveTouchDenial, BridgeLiveTouchScope,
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
#[derive(Clone)]
pub struct WorthQueryChangeCheckpoint {
    owner: RuntimeWorldOwnerIdentity,
    native: BridgeChangeCheckpoint,
}

/// An exact bounded page of first-parent publication coordinates.
pub struct WorthQueryChangeStreamPage {
    changes: BridgeChangeStreamPage,
    owner: RuntimeWorldOwnerIdentity,
}

impl WorthQueryChangeStreamPage {
    pub fn checkpoint(&self) -> WorthQueryChangeCheckpoint {
        WorthQueryChangeCheckpoint {
            owner: self.owner,
            native: self.changes.checkpoint(),
        }
    }

    /// The page reached the selected head.
    pub fn caught_up(&self) -> bool {
        self.changes.caught_up()
    }

    pub fn commits(
        &self,
    ) -> impl ExactSizeIterator<Item = worth_relational::facade::history::CommitId> + '_ {
        self.changes.changes().iter().map(|change| change.commit)
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn open_mainline_change_stream(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        disclosure: &WorthQueryAdmittedDisclosure,
        head: &ProductBranchObservation,
        after: Option<&WorthQueryChangeCheckpoint>,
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
        if let Some(after) = after {
            let same_owner = match owner.durable() {
                Some(durable) => after.owner.durable() == Some(durable),
                None => owner == after.owner,
            };
            if !same_owner {
                return Err(StreamDenial::CheckpointUnavailable);
            }
        }
        let changes = self
            .inner
            .runtime
            .bridge_ref()
            .ordinary()
            .open_change_stream(
                execution,
                after.map(|after| &after.native),
                commit,
                BridgeLiveTouchScope::WholeBranch,
            )
            .map_err(stream_denial)?;
        Ok(WorthQueryChangeStreamPage { changes, owner })
    }
}

fn stream_denial(cause: BridgeLiveTouchDenial) -> StreamDenial {
    match cause {
        BridgeLiveTouchDenial::Native(cause) => StreamDenial::Read(cause),
        _ => StreamDenial::CheckpointUnavailable,
    }
}
