//! Catch up on exact native changes before acknowledging a newer frontier.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::CommitId,
    publication::{MainlineTouchCursor, TouchedCommit, TouchedCommits},
};

use super::{BridgeLiveResumeBasis, BridgeLiveTouchDenial, BridgeLiveTouchScope};
use crate::facade::RuntimeBridge;

/// The acknowledged native frontier and its optional admitted forward route.
#[derive(Clone)]
pub struct BridgeChangeCheckpoint {
    basis: BridgeLiveResumeBasis,
    continuation: Option<MainlineTouchCursor>,
}

/// An exact, funded page under one selected native head. Install the new
/// checkpoint only after consuming the page.
pub struct BridgeChangeStreamPage {
    changes: TouchedCommits,
    checkpoint: BridgeChangeCheckpoint,
}

impl BridgeChangeStreamPage {
    pub fn changes(&self) -> &[TouchedCommit] {
        self.changes.commits()
    }

    pub fn checkpoint(&self) -> BridgeChangeCheckpoint {
        self.checkpoint.clone()
    }

    pub fn caught_up(&self) -> bool {
        self.changes.caught_up_to_latest
    }
}

impl RuntimeBridge {
    /// Start at a selected native head, or page after an acknowledged cursor.
    /// The caller supplies the head admitted by its truth owner. The cursor
    /// describes a native position and carries no authority.
    pub fn open_change_stream(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: Option<&BridgeChangeCheckpoint>,
        through: CommitId,
        scope: BridgeLiveTouchScope<'_>,
    ) -> Result<BridgeChangeStreamPage, BridgeLiveTouchDenial> {
        use BridgeLiveTouchDenial as Denial;
        const PAGE_SIZE: std::num::NonZeroUsize = std::num::NonZeroUsize::new(256).unwrap();
        self.relational_source()
            .ok_or(Denial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| {
                let start = after.map_or(through, |after| after.basis.commit);
                if let Some(after) = after {
                    if feed.position_of(start) != Some(after.basis.position) {
                        return Err(Denial::UnknownCommit);
                    }
                }
                let page = feed
                    .touched_mainline_after(
                        execution,
                        (start, through),
                        PAGE_SIZE,
                        scope.native(),
                        after.and_then(|after| after.continuation.as_ref()),
                    )
                    .map_err(Denial::Native)?
                    .ok_or(Denial::CheckpointUnavailable)?;
                let position = page.changes.next_cursor.ok_or(Denial::UnknownCommit)?;
                Ok(BridgeChangeStreamPage {
                    changes: page.changes,
                    checkpoint: BridgeChangeCheckpoint {
                        basis: BridgeLiveResumeBasis {
                            commit: page.checkpoint,
                            position,
                        },
                        continuation: page.continuation,
                    },
                })
            })
    }
}
