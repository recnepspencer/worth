//! Bounded-window WAL group commit for concurrent bundle publications.
//!
//! Every [`OrderedJournalBundle`] publication of one runtime submits to its
//! cohort queue. A bundle that finds no leader leads at once: it takes the
//! Home journal writer, publishes, syncs and returns without any artificial
//! wait. Bundles that arrive while a leader's WAL write and barrier are in
//! flight queue behind it; when it releases, the queue's head leads them as
//! one cohort. The leader admits each member in FIFO order against the batch
//! the members before it built, so a member that conflicts with an earlier
//! one never joins and never poisons the others, appends every admitted
//! member as one WAL member and waits for that member's one barrier.
//!
//! A cohort waits for the strictest barrier requested by its admitted
//! members, above the Store's configured floor. A failed or indeterminate
//! shared write answers every admitted member with that failure.
//!
//! A tail append ([`OrderedJournal::append_at_tail`]) rides the same queue
//! without naming a position: the leader assigns its journal's next position
//! while planning the cohort, after every earlier member of that journal, so
//! any number of concurrent tail appends to one journal commit at consecutive
//! positions in FIFO order and none of them races for a position.
//!
//! Home's relational commits do not reach this queue concurrently: they
//! publish through the led staging path, which Relational's single canonical
//! position stream already serializes and which coalesces staged entries into
//! one record batch on its own. The queue serves concurrent bundle callers.
//! It never holds its lock while taking the Home journal writer, the
//! ordered-journal owner or any WAL barrier.
use super::*;
use crate::physical_runtime::durability::WalCommitRequirement;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod cohort;
mod queued_entries;
mod tail_append;
use queued_entries::QueuedEntries;
use worth_store_ordered_journal::facade::{
    CohortAdmission, CohortQueue, LeaderTenure, MemberExit, QueueRefusal, WaitControls,
    WalGroupCommitPolicy,
};

type Failure = OrderedJournalBundleFailure;
type Interruption = Option<Arc<worth_execution::ExecutionInterruptionView>>;

/// How often a queued bundle that carries a cancellation view re-checks it.
const INTERRUPTION_POLL: Duration = Duration::from_millis(20);

/// The answer one cohort member receives from its leader.
pub(in crate::physical_runtime::ordered_journal) enum GroupCommitMemberOutcome {
    /// Every entry is durable at the cohort's achieved durability, or was
    /// already durable.
    Published(OrderedJournalBundlePublished),
    /// Refused before any effect on any of its journals.
    RefusedBeforeEffect(Failure),
    /// The shared WAL member's fate is unknown; its journals stay unresolved.
    IndeterminateFenced(Failure),
}

impl GroupCommitMemberOutcome {
    fn classify(result: Result<OrderedJournalBundlePublished, Failure>) -> Self {
        match result {
            Ok(published) => Self::Published(published),
            Err(failure) if failure.proven_no_effect() => Self::RefusedBeforeEffect(failure),
            Err(failure) => Self::IndeterminateFenced(failure),
        }
    }

    fn into_result(self) -> Result<OrderedJournalBundlePublished, Failure> {
        match self {
            Self::Published(published) => Ok(published),
            Self::RefusedBeforeEffect(failure) | Self::IndeterminateFenced(failure) => Err(failure),
        }
    }
}

/// A queued bundle's entries and its original request's controls.
pub(in crate::physical_runtime::ordered_journal) struct QueuedBundle {
    entries: QueuedEntries,
    interruption: Interruption,
    durability: WalCommitRequirement,
}

pub(in crate::physical_runtime::ordered_journal) type GroupCommitCoordinator =
    CohortQueue<QueuedBundle, GroupCommitMemberOutcome>;

impl OrderedJournalBundle<'_> {
    /// Publishes through the runtime's cohort queue: leads a cohort when no
    /// leader is active, otherwise waits for the cohort that carries it.
    pub(in crate::physical_runtime::ordered_journal) fn publish_grouped(
        self,
        interruption: Interruption,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let deadline = self.deadline()?;
        let runtime = self.runtime;
        let bytes = self.staged_payload_bytes();
        let durability = self.durability;
        let entries = QueuedEntries::Positioned(self.into_entries());
        runtime.publish_queued(entries, durability, deadline, bytes, interruption)
    }
}

impl ServingPhysicalRuntime {
    /// Submits one member to the cohort queue within its deadline: leads a
    /// cohort when no leader is active, otherwise waits for the cohort that
    /// carries it.
    #[expect(
        clippy::result_large_err,
        reason = "Preserves the bundle publication failure type"
    )]
    fn publish_queued(
        &self,
        entries: QueuedEntries,
        durability: WalCommitRequirement,
        deadline: PhysicalMutationDeadline,
        bytes: u64,
        interruption: Interruption,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let _operation = self.enter_serving_operation().map_err(|denial| {
            Failure::Idempotency(
                crate::physical_runtime::PhysicalMutationIdempotencyIssuanceDenial::Shutdown(
                    denial,
                ),
            )
        })?;
        let queue = self.group_commit_queue();
        let clock = self.monotonic_clock();
        let expiry = clock.now() + Duration::from_millis(deadline.signal_deadline().get());
        let now = || clock.now();
        let stopped = || {
            interruption
                .as_ref()
                .and_then(|view| view.check_live().err())
        };
        let controls = WaitControls {
            now: &now,
            stopped: &stopped,
            poll: interruption.as_ref().map(|_| INTERRUPTION_POLL),
        };
        let item = QueuedBundle {
            entries,
            interruption: interruption.clone(),
            durability,
        };
        match queue.submit(item, bytes, expiry, &controls) {
            CohortAdmission::Lead(tenure) => {
                self.lead_group_commit(tenure, expiry, &controls, interruption.as_deref())
            }
            CohortAdmission::Left(exit) => answer(exit),
        }
    }
}

/// A member's answer from how it left the queue.
fn answer(
    exit: MemberExit<GroupCommitMemberOutcome>,
) -> Result<OrderedJournalBundlePublished, Failure> {
    match exit {
        MemberExit::Settled(outcome) => outcome.into_result(),
        MemberExit::Refused(QueueRefusal::DeadlineElapsed) => Err(Failure::WriterBusy),
        MemberExit::Refused(QueueRefusal::Stopped(stop)) => {
            Err(Failure::OriginalRequestStopped(stop))
        }
        MemberExit::LeaderLost { effect_possible } => {
            Err(Failure::CohortLeaderLost { effect_possible })
        }
    }
}

impl ServingPhysicalRuntime {
    /// Leads one cohort: takes the Home journal writer within the leader's
    /// own deadline, publishes the cohort and hands leadership to the
    /// queue's head. A leader refused before the writer leaves the queue
    /// with no effect, and the next member leads instead.
    fn lead_group_commit(
        &self,
        mut tenure: LeaderTenure<'_, QueuedBundle, GroupCommitMemberOutcome>,
        expiry: Instant,
        controls: &WaitControls<'_>,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let queue = tenure.queue();
        let ticket = tenure.ticket();
        let remaining = expiry.saturating_duration_since((controls.now)());
        let writer = match (controls.stopped)() {
            Some(stop) => Err(Failure::OriginalRequestStopped(stop)),
            None if remaining.is_zero() => Err(Failure::WriterBusy),
            None => {
                let millis = u64::try_from(remaining.as_millis())
                    .unwrap_or(u64::MAX)
                    .max(1);
                let deadline = PhysicalMutationDeadline::after_milliseconds(millis)
                    .expect("positive remaining duration yields a non-zero millisecond deadline");
                super::admission::admit_home_writer(self, &[], deadline, interruption)
            }
        };
        let writer = match writer {
            Ok(writer) => writer,
            Err(failure) => {
                tenure.withdraw_own();
                return Err(failure);
            }
        };
        tenure.linger(expiry, controls);
        self.publish_cohort(&mut tenure, &writer);
        drop(writer);
        drop(tenure);
        answer(queue.collect(ticket))
    }

    /// Replaces the bounds of later cohorts. Cohorts in flight keep theirs.
    pub fn set_wal_group_commit_policy(&self, policy: WalGroupCommitPolicy) {
        self.group_commit_queue().set_policy(policy);
    }

    pub fn wal_group_commit_policy(&self) -> WalGroupCommitPolicy {
        self.group_commit_queue().policy()
    }

    /// Bundles queued behind a group commit leader and not yet taken into
    /// a cohort, for drains and inspection.
    pub fn queued_group_commit_bundles(&self) -> usize {
        self.group_commit_queue().queued()
    }

    fn group_commit_queue(&self) -> Arc<GroupCommitCoordinator> {
        Arc::clone(&self.ordered_journal_state().group_commit)
    }
}
