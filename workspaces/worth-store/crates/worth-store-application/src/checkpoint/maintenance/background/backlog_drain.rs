//! The Home's backlog drainer: one persistent thread beside the upkeep thread.
//!
//! It holds the serving runtime's one drain delegation and publishes the
//! WAL-first committed backlog whenever a commit finds it at the soft bound.
//! It never waits for a checkpoint: upkeep may spend seconds encoding and
//! writing one, and the backlog keeps draining beside it, so commits reach
//! the hard bound only when writers outrun the drain itself. Publications
//! from the drainer, the upkeep cycle, the checkpoint and a commit at the
//! hard bound serialize on Store's committed-publication serial, and none
//! needs or crosses the checkpoint's install fence.
//!
//! The drainer stops at retirement, at the upkeep thread's exit, or at a
//! terminal failure, which it records for every waiter. Its exit releases
//! the delegation before it is observable, and the upkeep thread publishes
//! its own exit only after the drainer's.
use super::{UpkeepSignal, UpkeepState, WORKER_STACK_BYTES};
use crate::checkpoint::maintenance::{panic_boundary::contain, UpkeepFailure};
use crate::checkpoint::operation::BacklogSource;
use crate::{
    ApplicationHomeCheckpointDenial as Denial,
    ApplicationHomeCheckpointMaintenanceDenial as Maintenance,
};
use std::sync::Arc;
use worth_store::physical_runtime::{CommittedBacklogDrainLease, PhysicalCommittedBacklogFailure};

impl UpkeepSignal {
    /// Ask the drainer to publish the backlog: one lock, one notify. A
    /// recorded terminal failure refuses; a retired drainer leaves the
    /// backlog to commits, which publish it inline again.
    pub(in crate::checkpoint) fn request_drain(&self) -> Result<(), Denial> {
        let mut state = self.lock();
        if !Self::serving(&state)? {
            return Ok(());
        }
        state.drain_requested = true;
        self.drain_wake.notify_one();
        Ok(())
    }

    /// Whether the drainer has a turn to run, or `None` once it must exit.
    fn drain_turn(state: &mut UpkeepState) -> Option<bool> {
        if state.stopping || state.upkeep_exiting || state.failure.is_some() {
            return None;
        }
        Some(std::mem::take(&mut state.drain_requested))
    }
}

/// Control allocations of the drainer beyond its stack.
pub(super) fn control_layout() -> Option<std::alloc::Layout> {
    let task =
        std::alloc::Layout::new::<(Arc<UpkeepSignal>, BacklogSource, CommittedBacklogDrainLease)>();
    let handle = std::alloc::Layout::new::<std::thread::JoinHandle<()>>();
    Some(task.extend(handle).ok()?.0.pad_to_align())
}

// Sanctioned category: Home automatic checkpoint isolation. Source item:
// backlog_drain::start. Exactly one persistent drainer per installed Home,
// started with and joined beside its upkeep thread at retirement.
#[expect(
    clippy::disallowed_methods,
    reason = "Home backlog drain: one persistent Host-funded worker publishes the committed backlog beside upkeep checkpoints and is joined at retirement"
)]
pub(super) fn start(
    signal: &Arc<UpkeepSignal>,
    source: BacklogSource,
    drain: CommittedBacklogDrainLease,
) -> Result<std::thread::JoinHandle<()>, Denial> {
    std::thread::Builder::new()
        .stack_size(WORKER_STACK_BYTES)
        .spawn({
            let signal = signal.clone();
            move || serve(&signal, &source, drain)
        })
        .map_err(|cause| Denial::Maintenance(Maintenance::WorkerCreation(cause.kind())))
}

/// Releases the delegation, then publishes the drainer's exit and any
/// terminal failure, unwinding included.
struct DrainExit<'a> {
    signal: &'a UpkeepSignal,
    drain: Option<CommittedBacklogDrainLease>,
    failure: Option<UpkeepFailure>,
}
impl Drop for DrainExit<'_> {
    fn drop(&mut self) {
        drop(self.drain.take());
        let mut state = self.signal.lock();
        state.drain_exited = true;
        let failure = if std::thread::panicking() {
            Some(UpkeepFailure::WorkerPanicked)
        } else {
            self.failure
        };
        state.failure = state.failure.or(failure);
        self.signal.wake.notify_all();
        self.signal.completed.notify_all();
    }
}

fn serve(signal: &UpkeepSignal, source: &BacklogSource, drain: CommittedBacklogDrainLease) {
    let mut exit = DrainExit {
        signal,
        drain: Some(drain),
        failure: None,
    };
    loop {
        let mut state = signal.lock();
        let requested = loop {
            match UpkeepSignal::drain_turn(&mut state) {
                None => break false,
                Some(true) => break true,
                Some(false) => {
                    state = signal
                        .drain_wake
                        .wait(state)
                        .unwrap_or_else(|error| error.into_inner());
                }
            }
        };
        drop(state);
        if !requested {
            return;
        }
        let mut turn = None;
        contain(|| turn = Some(source.drain()));
        let still_due = match turn {
            None => {
                exit.failure = Some(UpkeepFailure::WorkerPanicked);
                return;
            }
            // The Home released its serving runtime: nothing is left to drain.
            Some(None) | Some(Some(Err(PhysicalCommittedBacklogFailure::Shutdown(_)))) => return,
            Some(Some(Err(PhysicalCommittedBacklogFailure::PublicationStopped))) => {
                exit.failure = Some(UpkeepFailure::PublicationStopped);
                return;
            }
            // The chain went back untouched; the next commit at the soft
            // bound asks again.
            Some(Some(Err(PhysicalCommittedBacklogFailure::WalFlush))) => false,
            Some(Some(Ok(still_due))) => still_due,
        };
        if still_due {
            // Commits installed past the soft bound while this turn wrote.
            signal.lock().drain_requested = true;
        }
    }
}
