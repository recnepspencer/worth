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

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::PhysicalRootPublicationWorkFailure;
use crate::physical_runtime::{
    PhysicalRootPublicationWorkScope, PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
    SettledPhysicalWork,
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
        )
    }

    fn candidate_synchronization_workers(&self, artifacts: usize) -> usize {
        let ordered = self.runtime.upgrade().is_none_or(|runtime| {
            runtime
                .executor
                .record_serving_media()
                .orders_operations_exactly()
        });
        if ordered {
            1
        } else {
            artifacts.min(WORKERS)
        }
    }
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

/// Runs `execute` for the indices `0..count` on `workers` workers. Each worker
/// takes the next index in canonical order until none is left or a result
/// has `failed`, so the taken indices are a canonical prefix and an untaken
/// one follows a failure. Results come back by index, `None` where no worker
/// took one.
fn take_in_canonical_order<T: Send>(
    count: usize,
    workers: usize,
    execute: impl Fn(usize) -> T + Sync,
    failed: impl Fn(&T) -> bool + Sync,
) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let work = || {
        let mut taken = Vec::new();
        while !stopped.load(Ordering::Acquire) {
            let index = next.fetch_add(1, Ordering::AcqRel);
            if index >= count {
                break;
            }
            let result = execute(index);
            if failed(&result) {
                stopped.store(true, Ordering::Release);
            }
            taken.push((index, result));
        }
        taken
    };
    let taken = if workers > 1 {
        fan_out(workers, &work)
    } else {
        work()
    };
    let mut results = std::iter::repeat_with(|| None)
        .take(count)
        .collect::<Vec<_>>();
    for (index, result) in taken {
        results[index] = Some(result);
    }
    results
}

/// Runs `work` on the calling thread and `workers - 1` scoped threads and
/// joins them all; a worker's panic resumes on the calling thread.
#[expect(
    clippy::disallowed_methods,
    reason = "io-durability-fanout thread-builder=1: Store overlaps the independent file flushes of one root publication's candidate synchronizations; every worker joins before the publication continues."
)]
fn fan_out<T: Send>(workers: usize, work: &(impl Fn() -> Vec<T> + Sync)) -> Vec<T> {
    std::thread::scope(|scope| {
        let helpers = (1..workers)
            .map(|_| {
                std::thread::Builder::new()
                    .name("worth-store-candidate-sync".to_owned())
                    .spawn_scoped(scope, work)
            })
            .collect::<Vec<_>>();
        let mut taken = work();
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
