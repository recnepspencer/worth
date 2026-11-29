//! Incremental original-result retirement; final owner/task Drop is unbudgeted.
use crate::history::{CompositeHistoryCatalog, RuntimeWorldPublicationFrontier};
use crate::identity::CompositeCommitIdentity;
use std::sync::Arc;
use worth_execution::{CooperativeRetirementState, CooperativeStep};
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_relational::facade::branch::{
    RelationalBranchBasisPort, RelationalCommitResultSnapshotCleanup as NativeTask,
    RelationalCommitResultSnapshotCleanupDenial as NativeDenial,
    RelationalCommitResultSnapshotCleanupPending as NativePending,
    RelationalCommitResultSnapshotCleanupProgress as NativeProgress,
    RelationalCommitResultSnapshotRelease as Released,
};
use worth_relational::facade::{runtime::RelationalRuntime, transactions::CommitResult};

#[derive(Debug)]
pub struct RuntimeWorldResultSnapshotCleanup {
    native: RelationalBranchBasisPort,
    history: CompositeHistoryCatalog,
    frontier: RuntimeWorldPublicationFrontier,
    retirement:
        CooperativeRetirementState<SnapshotCursor, (), RuntimeWorldResultSnapshotCleanupReport>,
}

#[derive(Debug, Default)]
struct SnapshotCursor {
    after: Option<CompositeCommitIdentity>,
    current: Option<CurrentResult>,
    counts: RuntimeWorldResultSnapshotCleanupReport,
}

#[derive(Debug)]
struct CurrentResult {
    identity: CompositeCommitIdentity,
    original: Arc<CommitResult>,
    observer: Option<NativeTask>,
    last: bool,
}

#[derive(Debug)]
pub enum RuntimeWorldResultSnapshotCleanupDenial {
    Busy,
    Stopped(WorkCeilingDenial),
    CloseNotCompleted,
    OwnerUnavailable,
    InconsistentSealedCatalog,
    Native(NativeDenial),
}

#[derive(Debug)]
pub enum RuntimeWorldResultSnapshotCleanupProgress {
    Advanced,
    Complete(RuntimeWorldResultSnapshotCleanupReport),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RuntimeWorldResultSnapshotCleanupReport {
    released: usize,
    already_released: usize,
}
impl RuntimeWorldResultSnapshotCleanupReport {
    pub fn released(&self) -> usize {
        self.released
    }
    pub fn already_released(&self) -> usize {
        self.already_released
    }
}

impl RuntimeWorldResultSnapshotCleanup {
    pub(in crate::lifecycle) fn from_closed_owner(
        native: RelationalBranchBasisPort,
        history: CompositeHistoryCatalog,
        frontier: RuntimeWorldPublicationFrontier,
    ) -> Self {
        let retirement = if frontier.cleanup_is_empty() {
            CooperativeRetirementState::Retired {
                receipt: RuntimeWorldResultSnapshotCleanupReport::default(),
                original: (),
            }
        } else {
            CooperativeRetirementState::Retiring(Some(SnapshotCursor::default()))
        };
        Self {
            native,
            history,
            frontier,
            retirement,
        }
    }

    pub(in crate::lifecycle) fn completed_for(
        &self,
        owner: crate::identity::RuntimeWorldOwnerIdentity,
    ) -> bool {
        matches!(self.retirement, CooperativeRetirementState::Retired { .. })
            && self.frontier.belongs_to(owner)
    }

    /// One row visit or authenticated Native step. Home retains this task and
    /// both actual owners across every return. No owner calls occur under a
    /// World lock. A lost observer rejoins only the SAME original result cell.
    pub fn advance(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        owner: &RelationalRuntime,
    ) -> Result<RuntimeWorldResultSnapshotCleanupProgress, RuntimeWorldResultSnapshotCleanupDenial>
    {
        use RuntimeWorldResultSnapshotCleanupDenial as Denial;
        use RuntimeWorldResultSnapshotCleanupProgress as Progress;
        let step = self.retirement.advance_with(
            request,
            |cursor, request| {
                cursor.advance(request, &self.native, owner, &self.history, &self.frontier)
            },
            |_| Ok(()),
        )?;
        match step.into_progress(Denial::Busy, Denial::Stopped)? {
            None => Ok(Progress::Advanced),
            Some(()) => {
                let CooperativeRetirementState::Retired { receipt, .. } = self.retirement else {
                    unreachable!("complete cleanup carries its report");
                };
                Ok(Progress::Complete(receipt))
            }
        }
    }
}

impl SnapshotCursor {
    fn advance(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &RelationalBranchBasisPort,
        owner: &RelationalRuntime,
        history: &CompositeHistoryCatalog,
        frontier: &RuntimeWorldPublicationFrontier,
    ) -> Result<
        CooperativeStep<RuntimeWorldResultSnapshotCleanupReport>,
        RuntimeWorldResultSnapshotCleanupDenial,
    > {
        use RuntimeWorldResultSnapshotCleanupDenial as Denial;
        let last;
        if let Some(current) = self.current.as_mut() {
            // Native observes actual Complete before consulting a late stop.
            // original stays here even while the consuming observer is absent.
            let task = current.observer.take().unwrap_or_else(|| {
                native.begin_commit_result_snapshot_cleanup(current.original.clone())
            });
            match task.advance(request, owner) {
                NativeProgress::Pending { task, cause } => {
                    current.observer = Some(task);
                    return match cause {
                        NativePending::Advanced => Ok(CooperativeStep::Continue),
                        NativePending::Busy => Ok(CooperativeStep::Busy),
                        NativePending::Stopped(cause) => Ok(CooperativeStep::Stopped(cause)),
                    };
                }
                NativeProgress::Refused { task, cause } => {
                    current.observer = Some(task);
                    return Err(Denial::Native(cause));
                }
                NativeProgress::Complete { result, release } => {
                    current.original = result;
                    // Counts describe observed Complete variants, not which
                    // lost observer originally removed a registration.
                    match release {
                        Released::Released(_) => self.counts.released += 1,
                        Released::AlreadyReleased { .. } => self.counts.already_released += 1,
                    }
                    self.after = Some(current.identity.clone());
                    last = current.last;
                    // Same catalog still owns this result; this cannot be its
                    // final Drop. Native owner borrow also spans this return.
                    drop(self.current.take());
                }
            }
        } else {
            request.consult().map_err(Denial::Stopped)?;
            let row = history.try_result_snapshot_cleanup_row(frontier, self.after.as_ref())?;
            if let Some(original) = row.result {
                last = false;
                self.current = Some(CurrentResult {
                    identity: row.identity,
                    original,
                    observer: None,
                    last: row.last,
                });
            } else {
                self.after = Some(row.identity);
                last = row.last;
            }
        }
        // Last captured identity completes terminal state immediately, with no
        // extra request check that could hide an already observed completion.
        if last {
            Ok(CooperativeStep::Complete(self.counts))
        } else {
            Ok(CooperativeStep::Continue)
        }
    }
}

#[cfg(test)]
mod tests;

use worth_execution::report::Disposition::{Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, WithFreshAuthority};

crate::denial_report::world_denial_report!(RuntimeWorldResultSnapshotCleanupDenial, "result_snapshot_cleanup", {
    Self::Busy => (
        "busy",
        "Another operation holds the World result snapshot cleanup.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Stopped(cause) => (
        "stopped",
        "The execution request stopped World result snapshot cleanup.",
        (from cause)
    ),
    Self::CloseNotCompleted => (
        "close_not_completed",
        "Complete World close before cleaning up result snapshots.",
        (Conflict, Final)
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World result snapshot owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::InconsistentSealedCatalog => (
        "inconsistent_sealed_catalog",
        "The sealed World result snapshot catalog is inconsistent.",
        (Defect, Escalate)
    ),
    Self::Native(cause) => (
        "native",
        "Relational refused result snapshot cleanup.",
        (via crate::denial_report::result_snapshot_cleanup(cause))
    ),
});
