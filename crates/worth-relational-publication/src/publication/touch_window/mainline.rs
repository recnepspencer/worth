//! Page the exact native first-parent chain in publication order.
use std::sync::{Arc, Weak};

use crate::runtime::state::subsystems::history::canonical_publication_routes::RelationalCanonicalPublicationRoutes;
use crate::runtime::state::subsystems::history::history_canonical_routes::settled_performed_commit_receipt;

use worth_execution::{MapKernelStop, WorkCeilingDenial};

use super::*;

/// An immutable route through one selected head. Its backing retains only
/// commit coordinates, with custody in the execution budget that admitted it.
#[derive(Clone)]
pub struct MainlineTouchCursor {
    owner: Weak<RelationalCanonicalPublicationRoutes>,
    route: Arc<FundedRows<CommitId>>,
    consumed: usize,
}

impl MainlineTouchCursor {
    fn after(&self) -> CommitId {
        self.route.rows[self.consumed - 1]
    }

    fn through(&self) -> CommitId {
        *self.route.rows.last().expect("a continuation has a head")
    }
}

pub struct MainlineTouchPage {
    pub changes: TouchedCommits,
    pub checkpoint: CommitId,
    pub continuation: Option<MainlineTouchCursor>,
}

impl CommitTouchFeed<'_> {
    /// Admit commit coordinates only, in first-parent publication order.
    /// Export checks the canonical body separately as it takes each coordinate.
    pub fn first_parent_commits(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: CommitId,
        through: CommitId,
    ) -> Result<Option<impl AsRef<[CommitId]>>, Denial> {
        if after == through {
            return Ok(Some(FundedRows::new()));
        }
        let mut admitted = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            admitted = Some(self.admit_mainline(execution, context, after, through));
        });
        match (stage, admitted) {
            (Ok(_), Some(result)) => result,
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed mainline admission"),
        }
    }

    /// Read a page in `(after, through]`. Route admission visits the selected
    /// first-parent suffix once, retaining only coordinates. Continuations
    /// for the same head visit at most one page of envelopes. A new head
    /// invalidates that route and is admitted from the acknowledged position.
    pub fn touched_mainline_after(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        (after, through): (CommitId, CommitId),
        maximum_commits: std::num::NonZeroUsize,
        interest: CommitTouchInterest<'_>,
        continuation: Option<&MainlineTouchCursor>,
    ) -> Result<Option<MainlineTouchPage>, Denial> {
        let mut selected = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            selected = Some(self.select_mainline_page(
                execution,
                context,
                (after, through),
                maximum_commits.get(),
                interest,
                continuation,
            ));
        });
        match (stage, selected) {
            (Ok(_), Some(result)) => result,
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed mainline touch selection"),
        }
    }

    fn select_mainline_page(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        (after, through): (CommitId, CommitId),
        maximum_commits: usize,
        interest: CommitTouchInterest<'_>,
        continuation: Option<&MainlineTouchCursor>,
    ) -> Result<Option<MainlineTouchPage>, Denial> {
        let owner = Arc::downgrade(&self.history.canonical_publication_routes);
        let cursor = if let Some(cursor) = continuation.filter(|cursor| {
            cursor.owner.ptr_eq(&owner) && cursor.through() == through && cursor.after() == after
        }) {
            cursor.clone()
        } else {
            let Some(route) = self.admit_mainline(execution, context, after, through)? else {
                return Ok(None);
            };
            MainlineTouchCursor {
                owner,
                route: Arc::new(route),
                consumed: 0,
            }
        };
        let end = cursor
            .consumed
            .saturating_add(maximum_commits)
            .min(cursor.route.rows.len());
        let mut checkpoint = after;
        let mut commits = FundedRows::new();
        for &commit in &cursor.route.rows[cursor.consumed..end] {
            let Some(row) =
                self.mainline_touch(execution, context, (checkpoint, commit), interest)?
            else {
                return Ok(None);
            };
            if let Some(row) = row {
                commits.push(*execution, context, row)?;
            }
            checkpoint = commit;
        }
        let work_remaining = end < cursor.route.rows.len();
        Ok(Some(MainlineTouchPage {
            changes: TouchedCommits {
                commits,
                next_cursor: Some(
                    self.position_of(checkpoint)
                        .ok_or(Denial::ContentInconsistency)?,
                ),
                work_remaining,
                caught_up_to_latest: !work_remaining,
            },
            checkpoint,
            continuation: work_remaining.then_some(MainlineTouchCursor {
                owner: cursor.owner,
                route: cursor.route,
                consumed: end,
            }),
        }))
    }

    fn admit_mainline(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        after: CommitId,
        through: CommitId,
    ) -> Result<Option<FundedRows<CommitId>>, Denial> {
        let Some(floor) = self.position_of(after) else {
            return Ok(None);
        };
        let mut route = FundedRows::new();
        let mut current = through;
        while current != after {
            context.checkpoint(1).map_err(WorkCeilingDenial::Stopped)?;
            if self
                .position_of(current)
                .is_none_or(|position| position <= floor)
            {
                return Ok(None);
            }
            let receipt = settled_performed_commit_receipt(self.history, current)
                .or_else(|| self.history.commit_receipt(current));
            let Some(parent) = receipt.and_then(|receipt| receipt.parents.first().copied()) else {
                return Ok(None);
            };
            route.push(*execution, context, current)?;
            current = parent;
        }
        route.rows.reverse();
        Ok(Some(route))
    }

    fn mainline_touch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        (parent, commit): (CommitId, CommitId),
        interest: CommitTouchInterest<'_>,
    ) -> Result<Option<Option<TouchedCommit>>, Denial> {
        context.checkpoint(1).map_err(WorkCeilingDenial::Stopped)?;
        let Some(envelope) = self.mainline_envelope(execution, commit)? else {
            return Ok(None);
        };
        if envelope.commit.parents.first() != Some(&parent) {
            return Ok(None);
        }
        let Some(touches) = envelope.descriptive_touches().exact_touches() else {
            return Ok(None);
        };
        context
            .checkpoint(touches.len() as u64)
            .map_err(WorkCeilingDenial::Stopped)?;
        let CommitMatch::Exact(entities) =
            select_touches(*execution, context, interest, Some(touches), false)?
        else {
            return Ok(Some(None));
        };
        let position = self
            .position_of(commit)
            .ok_or(Denial::ContentInconsistency)?;
        Ok(Some(Some(TouchedCommit {
            commit,
            position,
            entities: Some(entities),
        })))
    }

    fn mainline_envelope(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: CommitId,
    ) -> Result<Option<Arc<worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelope>>, Denial>{
        match self.history.demand_commit_envelope(execution, commit) {
            Ok(envelope) => Ok(envelope),
            Err(Denial::StorageUnavailable(_)) => Ok(None),
            Err(cause) => Err(cause),
        }
    }
}

impl AsRef<[CommitId]> for FundedRows<CommitId> {
    fn as_ref(&self) -> &[CommitId] {
        &self.rows
    }
}
