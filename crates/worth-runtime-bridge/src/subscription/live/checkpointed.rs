//! Catch up on exact native changes before acknowledging a newer frontier.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::CommitId,
    publication::{TouchedCommit, TouchedCommits},
};

use super::{
    BridgeLiveResumeBasis, BridgeLiveTouchDenial, BridgeLiveTouchScope,
    BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY,
};
use crate::facade::RuntimeBridge;

/// An exact, funded suffix under one selected native head. Install the new
/// checkpoint only after consuming the page. Keeping the old checkpoint allows
/// retry of the same suffix after an interrupted delivery.
pub struct BridgeChangeStreamPage {
    changes: TouchedCommits,
    checkpoint: BridgeLiveResumeBasis,
}

impl BridgeChangeStreamPage {
    pub fn changes(&self) -> &[TouchedCommit] {
        self.changes.commits()
    }

    pub fn checkpoint(&self) -> BridgeLiveResumeBasis {
        self.checkpoint
    }
}

impl RuntimeBridge {
    /// Open a checkpointed native stream page against the selected head. The
    /// caller supplies the head admitted by its truth owner. The checkpoint
    /// describes a native position and carries no authority. Live coalesced
    /// wakeups can signal which head to select for the next exact page.
    pub fn open_change_stream(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: BridgeLiveResumeBasis,
        through: CommitId,
        scope: BridgeLiveTouchScope<'_>,
    ) -> Result<BridgeChangeStreamPage, BridgeLiveTouchDenial> {
        use BridgeLiveTouchDenial as Denial;
        self.relational_source()
            .ok_or(Denial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| {
                if feed.position_of(after.commit) != Some(after.position) {
                    return Err(Denial::UnknownCommit);
                }
                let position = feed.position_of(through).ok_or(Denial::UnknownCommit)?;
                let changes = feed
                    .touched_mainline_after(
                        execution,
                        after.commit,
                        through,
                        BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY,
                        scope.native(),
                    )
                    .map_err(Denial::Native)?
                    .ok_or(Denial::CheckpointUnavailable)?;
                Ok(BridgeChangeStreamPage {
                    changes,
                    checkpoint: BridgeLiveResumeBasis {
                        commit: through,
                        position,
                    },
                })
            })
    }
}
