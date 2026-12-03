//! Bounded selection from canonical publication history across authoring branches.
use super::canonical_history::try_patch_stream_commits_after;
mod branch_span;
mod live;
mod mainline;
mod matching;
mod span_touches;
use crate::runtime::state::subsystems::history::history_canonical_routes::RelationalPublicationHistory;
pub use branch_span::{CommitTouchSpan, CommitTouchSpanVerdict};
use contracts::execution::denial_cause::RelationalExecutionDenialCause as Denial;
use contracts::history::data::coordinates::{BranchId, CommitId};
use contracts::identity::data::{EntityId, KindId};
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use contracts::storage::data::storage_unavailable::{
    RelationalStorageSubject, RelationalStorageUnavailable, RelationalStorageUnavailableCause,
};
pub(crate) use live::CommitTouchListeners;
pub use live::CommitTouchPublication;
pub use mainline::{MainlineTouchCursor, MainlineTouchPage};
use matching::{select_touches, CommitMatch};
pub use span_touches::{CommitSpanRead, CommitTouchRange, CommitTouchRangeOutcome};
use std::collections::BTreeSet;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionRequest, MapKernelContext,
};
use worth_relational_contracts::internal_port as contracts;

#[derive(Clone, Copy)]
pub enum CommitTouchEntities<'a> {
    Set(&'a BTreeSet<EntityId>),
    Slice(&'a [EntityId]),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RelationMembership(pub KindId, pub EntityId, pub EntityId);

#[derive(Clone, Copy)]
pub enum CommitTouchInterest<'a> {
    EveryCommit(CommitTouchEntities<'a>),
    Entities(CommitTouchEntities<'a>),
    RelationMembership(RelationMembership),
    EntityKind(KindId),
    EntityAspect(EntityId, &'a worth_foundational::facade::AspectKey),
}

pub struct CommitTouchWindow<'a> {
    /// None selects every authoring branch.
    pub branch: Option<&'a BranchId>,
    pub after: Option<PatchStreamPosition>,
    /// An inclusive publication position ceiling, independent of commit ID allocation.
    pub through: Option<PatchStreamPosition>,
    pub maximum_commits: usize,
    pub interest: CommitTouchInterest<'a>,
}

pub struct TouchedCommit {
    pub position: PatchStreamPosition,
    pub commit: CommitId,
    entities: Option<ExecutionOrderedMap<EntityId, ()>>,
}

impl TouchedCommit {
    /// An unavailable touch graph conservatively matches all watched entities.
    pub fn touches(&self, entity: &EntityId) -> bool {
        self.entities
            .as_ref()
            .is_none_or(|entities| entities.get(entity).is_some())
    }

    pub fn has_exact_touches(&self) -> bool {
        self.entities.is_some()
    }
}

pub struct TouchedCommits {
    commits: FundedRows<TouchedCommit>,
    pub next_cursor: Option<PatchStreamPosition>,
    /// Another relevant commit lies inside the selected window.
    pub work_remaining: bool,
    /// The cursor reached the selected branch head or the global stream tip.
    pub caught_up_to_latest: bool,
}

impl TouchedCommits {
    pub fn commits(&self) -> &[TouchedCommit] {
        &self.commits.rows
    }
}

pub struct CommitTouchFeed<'a> {
    history: &'a RelationalPublicationHistory,
}

impl<'a> CommitTouchFeed<'a> {
    pub fn new(history: &'a RelationalPublicationHistory) -> Self {
        Self { history }
    }

    /// Register for newly settled publications. The receiver owns the listener.
    /// Listeners must not reenter the publishing runtime.
    pub fn listen(
        &self,
        listener: &std::sync::Arc<dyn Fn(CommitTouchPublication<'_>) + Send + Sync>,
    ) {
        self.history
            .canonical_publication_routes
            .touch_listeners
            .insert(listener);
    }

    pub fn latest_position(&self) -> Option<PatchStreamPosition> {
        self.history.latest_patch_stream_position()
    }

    pub fn position_of(&self, commit: CommitId) -> Option<PatchStreamPosition> {
        self.history.canonical_stream_position(commit)
    }

    /// Borrow canonical envelopes one at a time. A request refusal returns no
    /// cursor or partial results, so the caller can retry the original window.
    pub fn touched_commits_after(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        window: CommitTouchWindow<'_>,
    ) -> Result<TouchedCommits, Denial> {
        let mut result = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            result = Some(self.select(execution, context, window));
        });
        match (stage, result) {
            (Ok(_), Some(result)) => result,
            (
                Err(worth_execution::WorkCeilingDenial::Stopped(
                    worth_execution::MapKernelStop::NestedStopped,
                )),
                Some(Err(cause)),
            ) => Err(cause),
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed touch feed stage"),
        }
    }

    pub fn selected_latest(
        &self,
        branch: Option<&BranchId>,
    ) -> Result<Option<PatchStreamPosition>, Denial> {
        let Some(branch) = branch else {
            return Ok(self.latest_position());
        };
        let Some(commit) = self
            .history
            .branch_cell(branch)
            .and_then(|cell| cell.root())
            .and_then(|root| root.commit_id())
        else {
            return Ok(None);
        };
        self.position_of(commit)
            .map(Some)
            .ok_or(Denial::ContentInconsistency)
    }

    fn select(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        window: CommitTouchWindow<'_>,
    ) -> Result<TouchedCommits, Denial> {
        let latest = self.selected_latest(window.branch)?;
        let through = window
            .through
            .map_or(latest, |position| latest.min(Some(position)))
            .filter(|position| position.0 != 0);
        let mut batch = TouchedCommits {
            commits: FundedRows::new(),
            next_cursor: window.after,
            work_remaining: false,
            caught_up_to_latest: false,
        };
        // Each lookup temporarily holds up to two one-row route vectors and a
        // merge node. The result rows and entity matches have separate custody.
        let _lookup = if batch.next_cursor < through {
            execution.reserve_retained_memory_in_stage(context, 512)?
        } else {
            None
        };
        while batch.next_cursor < through {
            context
                .checkpoint(1)
                .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
            let references = try_patch_stream_commits_after(self.history, batch.next_cursor, 1)
                .map_err(|cause| {
                    storage_denial(batch.next_cursor.unwrap_or(PatchStreamPosition(0)), cause)
                })?;
            let expected =
                PatchStreamPosition(batch.next_cursor.map_or(1, |position| position.0 + 1));
            let reference = references
                .first()
                .filter(|row| row.position == expected)
                .ok_or_else(|| {
                    storage_denial(expected, RelationalStorageUnavailableCause::MissingMember)
                })?;
            let envelope = self
                .history
                .demand_commit_envelope(execution, reference.commit_id)?
                .ok_or_else(|| {
                    storage_denial(
                        reference.position,
                        RelationalStorageUnavailableCause::MissingMember,
                    )
                })?;
            if window
                .branch
                .is_none_or(|branch| *branch == envelope.commit.branch_id)
            {
                let full = batch.commits.rows.len() == window.maximum_commits;
                let matched = select_touches(
                    *execution,
                    context,
                    window.interest,
                    envelope.descriptive_touches().exact_touches(),
                    full,
                )?;
                if !matches!(matched, CommitMatch::Irrelevant) {
                    if full {
                        batch.work_remaining = true;
                        break;
                    }
                    batch.commits.push(
                        *execution,
                        context,
                        TouchedCommit {
                            position: reference.position,
                            commit: reference.commit_id,
                            entities: match matched {
                                CommitMatch::Exact(entities) => Some(entities),
                                CommitMatch::Possible => None,
                                CommitMatch::Irrelevant => unreachable!("selected relevant commit"),
                            },
                        },
                    )?;
                }
            }
            batch.next_cursor = Some(reference.position);
        }
        batch.caught_up_to_latest = batch.next_cursor >= latest;
        Ok(batch)
    }
}

struct FundedRows<T> {
    rows: Vec<T>,
    memory: Option<ExecutionMemoryReservation>,
}

impl<T> FundedRows<T> {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            memory: None,
        }
    }

    fn push(
        &mut self,
        execution: ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        row: T,
    ) -> Result<(), Denial> {
        if self.rows.len() == self.rows.capacity() {
            let capacity = self
                .rows
                .len()
                .max(1)
                .checked_mul(2)
                .ok_or(Denial::MemoryOverflow)?;
            let bytes = capacity
                .checked_mul(std::mem::size_of::<T>())
                .ok_or(Denial::MemoryOverflow)?;
            context
                .checkpoint(self.rows.len() as u64)
                .map_err(worth_execution::WorkCeilingDenial::Stopped)?;
            let _old_backing = execution.reserve_retained_memory_in_stage(
                context,
                (self.rows.capacity() * std::mem::size_of::<T>()) as u64,
            )?;
            if let Some(memory) = &mut self.memory {
                memory
                    .resize(bytes as u64)
                    .map_err(worth_execution::LeaseDenial::MemoryExhausted)
                    .map_err(worth_execution::WorkCeilingDenial::Admission)?;
            } else {
                self.memory = execution.reserve_retained_memory_in_stage(context, bytes as u64)?;
            }
            self.rows
                .try_reserve_exact(capacity - self.rows.len())
                .map_err(|_| Denial::AllocationFailed)?;
        }
        self.rows.push(row);
        Ok(())
    }
}

fn storage_denial(
    position: PatchStreamPosition,
    cause: RelationalStorageUnavailableCause,
) -> Denial {
    Denial::StorageUnavailable(RelationalStorageUnavailable {
        subject: RelationalStorageSubject::Envelope(position),
        cause,
    })
}
