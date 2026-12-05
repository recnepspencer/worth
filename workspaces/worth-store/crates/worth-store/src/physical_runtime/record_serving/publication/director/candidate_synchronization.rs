//! Synchronization of one root publication's candidate artifacts.
//!
//! Every candidate artifact a publication wrote must be durable before it
//! replaces its catalog. Each synchronization is a separate root-publication
//! work, admitted, executed and settled as before, and each is a durability
//! barrier over bytes already written to a distinct file: no ordering among
//! them is observable. A filesystem flush waits on the device, so flushing a
//! publication's 12 to 57 artifacts one after another made the flushes most
//! of its cost (2.5 ms each on the measured Windows NVMe host, 58 ms for a
//! median publication), while flushes of distinct files overlap.
//!
//! The works therefore run on up to `WORKERS` threads. Each worker takes the
//! next artifact in canonical order until none is left or a synchronization
//! has failed; a failure stops further takes, and the caller refuses the
//! publication before its catalog replacement exactly as for a serial
//! failure. While the media keys fault or pause rules to its exact operation
//! sequence, a single worker runs them in canonical order and stops at the
//! first failure, which is the serial loop this replaces.
//! `specs/lean/candidate_synchronization_fanout` proves that the catalog is
//! replaced only after every artifact synchronized, that a failure never
//! replaces it, and the span bound.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::PhysicalRootPublicationWorkFailure;
use crate::physical_runtime::instance::RecordSchedulerReservationDenial;
use crate::physical_runtime::{
    PhysicalRootPublicationWorkScope, PhysicalSchedulerDenial, PhysicalWorkCapacity,
    PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence, SettledPhysicalWork,
};
use worth_store_io_scheduler::foreground_reservation::{
    ForegroundReservationAdmissionDenial, PhysicalInstanceForegroundAdmissionDenial,
};

/// Most synchronizations of one publication in flight at once.
const WORKERS: usize = 16;

/// One candidate synchronization's result, in the caller's canonical order:
/// `None` for an artifact no worker took because another one failed first.
pub(super) type CandidateSynchronization =
    Option<Result<SettledPhysicalWork, PhysicalRootPublicationWorkFailure>>;

impl RecordPublicationDirector {
    /// Executes every scope in `scopes`, one candidate synchronization each,
    /// and returns their results in the same order.
    pub(super) fn synchronize_candidate_artifacts(
        &self,
        scopes: &[PhysicalRootPublicationWorkScope],
    ) -> Vec<CandidateSynchronization> {
        take_in_canonical_order(
            scopes.len(),
            self.candidate_synchronization_workers(scopes.len()),
            |index| self.root_work.execute(scopes[index]),
            |result| !synchronized(result),
            is_pre_effect_capacity_deferral,
        )
    }

    fn candidate_synchronization_workers(&self, artifacts: usize) -> usize {
        let Some(runtime) = self.runtime.upgrade() else {
            return 1;
        };
        if runtime
            .executor
            .record_serving_media()
            .orders_operations_exactly()
        {
            return 1;
        }
        let bound = capacity_worker_bound(
            runtime.submission.capacity(),
            self.root_work.root_publication_semantic_bytes(),
        );
        artifacts.min(bound)
    }
}

/// Concurrent candidate-synchronization workers the Store's configured work
/// and scheduler capacity admit without self-inflicted exhaustion.
pub(super) fn capacity_worker_bound(
    capacity: PhysicalWorkCapacity,
    semantic_bytes: usize,
) -> usize {
    // Foreground scheduler withholds QUEUE_PROGRESS_HEADROOM = 1 when commands > 1.
    let queue_slots = if capacity.commands() > 1 {
        capacity.commands() - 1
    } else {
        1
    };
    let byte_slots = capacity.total_semantic_bytes() / semantic_bytes.max(1);
    queue_slots
        .min(capacity.dispatch_permits())
        .min(capacity.total_scope_members())
        .min(byte_slots)
        .clamp(1, WORKERS)
}

/// Whether `result` is a pre-effect capacity or fairness deferral that a
/// concurrent helper can retreat from without tripping publication failure.
fn is_pre_effect_capacity_deferral(
    result: &Result<SettledPhysicalWork, PhysicalRootPublicationWorkFailure>,
) -> bool {
    matches!(
        result,
        Err(PhysicalRootPublicationWorkFailure::SubmissionDeferred(_)
            | PhysicalRootPublicationWorkFailure::SchedulerReservation(
                RecordSchedulerReservationDenial::Admission(
                    PhysicalInstanceForegroundAdmissionDenial::Foreground(
                        ForegroundReservationAdmissionDenial::InsufficientCapacity(_)
                    )
                ) | RecordSchedulerReservationDenial::OwedBackgroundTurn
            )
            | PhysicalRootPublicationWorkFailure::Scheduler(
                PhysicalSchedulerDenial::EffectSlotsExhausted
            ))
    )
}

/// Whether one synchronization completed its publication effect.
pub(super) fn synchronized(
    result: &Result<SettledPhysicalWork, PhysicalRootPublicationWorkFailure>,
) -> bool {
    result.as_ref().is_ok_and(|settled| {
        matches!(
            settled.evidence(),
            PhysicalWorkSettlementEvidence::PublicationEffect { .. }
        ) && settled.evidence().fate() == PhysicalWorkEffectFate::PublicationCompleted
    })
}

/// Whether every synchronization completed its publication effect and names
/// it, so the publication may replace its catalog.
pub(super) fn every_effect_completed(results: &[CandidateSynchronization]) -> bool {
    every_taken_and(results, |result| {
        synchronized(result)
            && result
                .as_ref()
                .is_ok_and(|settled| settled.effect_identity().is_some())
    })
}

/// Whether a worker took every index and each result is `completed`; an
/// untaken index refuses exactly as a failed one does.
fn every_taken_and<T>(results: &[Option<T>], completed: impl Fn(&T) -> bool) -> bool {
    results
        .iter()
        .all(|result| result.as_ref().is_some_and(&completed))
}

struct ActiveHelperGuard<'a>(&'a AtomicUsize);

impl Drop for ActiveHelperGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Runs `execute` for the indices `0..count` on `workers` workers. Each worker
/// takes the next index in canonical order until none is left or a result
/// has `failed`, so the taken indices are a canonical prefix and an untaken
/// one follows a failure. When multiple workers are active and one receives a
/// pre-effect capacity deferral (`can_defer`), it returns that index to the
/// deferred queue and exits the parallel phase; once every helper has joined,
/// the calling thread drains deferred and remaining indices serially if no
/// non-deferral failure occurred. Results come back by index, `None` where no
/// worker took one.
fn take_in_canonical_order<T: Send>(
    count: usize,
    workers: usize,
    execute: impl Fn(usize) -> T + Sync,
    failed: impl Fn(&T) -> bool + Sync,
    can_defer: impl Fn(&T) -> bool + Sync,
) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let active_helpers = AtomicUsize::new(0);
    let deferred: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::new());
    let work = |is_helper: bool| {
        let mut taken = Vec::new();
        while !stopped.load(Ordering::Acquire) {
            let index = next.fetch_add(1, Ordering::AcqRel);
            if index >= count {
                break;
            }
            let result = execute(index);
            if failed(&result)
                && can_defer(&result)
                && (is_helper || active_helpers.load(Ordering::Acquire) > 0)
            {
                deferred
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((index, result));
                break;
            }
            if failed(&result) {
                stopped.store(true, Ordering::Release);
            }
            taken.push((index, result));
        }
        taken
    };
    let mut taken = if workers > 1 {
        fan_out(workers, &active_helpers, &work)
    } else {
        work(false)
    };
    let mut deferred_entries = std::mem::take(
        &mut *deferred
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    if !stopped.load(Ordering::Acquire) {
        deferred_entries.sort_unstable_by_key(|(index, _)| *index);
        for (index, _) in deferred_entries {
            let result = execute(index);
            let is_fail = failed(&result);
            taken.push((index, result));
            if is_fail {
                stopped.store(true, Ordering::Release);
                break;
            }
        }
        if !stopped.load(Ordering::Acquire) {
            taken.extend(work(false));
        }
    } else {
        taken.extend(deferred_entries);
    }
    let mut results = std::iter::repeat_with(|| None)
        .take(count)
        .collect::<Vec<_>>();
    for (index, result) in taken {
        results[index] = Some(result);
    }
    results
}

/// Runs `work(false)` on the calling thread and `work(true)` on up to
/// `workers - 1` scoped threads and joins them all; a worker's panic resumes
/// on the calling thread.
#[expect(
    clippy::disallowed_methods,
    reason = "io-durability-fanout thread-builder=1: Store overlaps the independent file flushes of one root publication's candidate synchronizations; every worker joins before the publication continues."
)]
fn fan_out<T: Send>(
    workers: usize,
    active_helpers: &AtomicUsize,
    work: &(impl Fn(bool) -> Vec<T> + Sync),
) -> Vec<T> {
    std::thread::scope(|scope| {
        let helpers = (1..workers)
            .map(|_| {
                active_helpers.fetch_add(1, Ordering::AcqRel);
                let spawned = std::thread::Builder::new()
                    .name("worth-store-candidate-sync".to_owned())
                    .spawn_scoped(scope, || {
                        let _guard = ActiveHelperGuard(active_helpers);
                        work(true)
                    });
                if spawned.is_err() {
                    active_helpers.fetch_sub(1, Ordering::AcqRel);
                }
                spawned
            })
            .collect::<Vec<_>>();
        let mut taken = work(false);
        for helper in helpers {
            // A helper that could not start took nothing: the others,
            // including this thread, take every artifact it would have.
            let Ok(helper) = helper else { continue };
            match helper.join() {
                Ok(more) => taken.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        taken
    })
}

#[cfg(test)]
#[path = "candidate_synchronization/tests.rs"]
mod tests;
