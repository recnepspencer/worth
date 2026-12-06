//! One persistent Home-owned upkeep thread runs due checkpoints off the commit path.
//!
//! Its sibling, the backlog drainer (`backlog_drain`), owns the Store's
//! WAL-first committed backlog: a commit whose backlog reaches the soft bound
//! wakes the drainer, which publishes it beside commits and beside an upkeep
//! checkpoint in flight. A cycle that finds the backlog due still publishes
//! it before its checkpoint, so a stopped publication is terminal whichever
//! thread meets it. A commit publishes the backlog itself only at the hard
//! bound, when writers outrun the drain.
//!
//! A commit that may have made a checkpoint due only raises `requested` and
//! signals the thread: one lock, one notify, no allocation. Commits keep
//! appending to the WAL while the checkpoint captures and encodes its
//! sections. Store orders a commit behind, never refuses it beside, the
//! three root-changing steps that exclude commits: the checkpoint record's
//! publication, the WAL checkpoint's fenced chain publication, and bounded
//! reclamation under the Home journal writer. Beyond that ordering, a commit
//! waits only when the WAL that no completed checkpoint covers has reached
//! the hard bound; it then
//! waits for completed cycles while polling the caller's stops, and refuses with
//! `BackpressureExceeded` once consecutive cycles complete no checkpoint and
//! leave the debt unrelieved. One such cycle may be a commit that raced
//! capture; the next cycle runs while this writer is parked. The hard bound
//! is the one installed with the thread, never a caller's.
//! Retirement stops and joins both threads; a panicked cycle or drain turn is
//! kept as health and refuses every later wake and the close capture.
mod backlog_drain;
#[cfg(test)]
mod cycle_controls;

use super::worker::{MaintenanceWorker, WORKER_STACK_BYTES};
use super::{panic_boundary::contain, UpkeepFailure};
use crate::checkpoint::operation::UpkeepSource;
use crate::{
    ApplicationHomeCheckpointDenial as Denial,
    ApplicationHomeCheckpointMaintenanceDenial as Maintenance,
};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{CommittedBacklogDrainLease, PhysicalCommittedBacklogFailure};

/// Consecutive unrelieving cycles a parked writer observes before refusing.
const FAILED_CYCLES_BEFORE_REFUSAL: u32 = 2;
const BACKPRESSURE_POLL: Duration = Duration::from_millis(20);

#[derive(Debug, Default)]
struct UpkeepState {
    requested: bool,
    stopping: bool,
    exited: bool,
    failure: Option<UpkeepFailure>,
    completed_cycles: u64,
    /// The last completed cycle published a checkpoint.
    last_cycle_relieved: bool,
    /// A commit found the backlog at the soft bound since the drainer's last turn.
    drain_requested: bool,
    /// The upkeep thread is leaving: the drainer exits before it does.
    upkeep_exiting: bool,
    drain_exited: bool,
    #[cfg(test)]
    panic_next_cycle: bool,
    #[cfg(test)]
    hold_next_cycle: bool,
    #[cfg(test)]
    holding: bool,
}

/// The commit-facing half: wakes, backpressure and worker health.
#[derive(Debug)]
pub(in crate::checkpoint) struct UpkeepSignal {
    state: Mutex<UpkeepState>,
    wake: Condvar,
    drain_wake: Condvar,
    completed: Condvar,
    /// Uncovered WAL bytes at which a commit waits: the installed limit.
    hard: u64,
}

/// The Home-owned half: the only handle that can stop and join the threads.
#[derive(Debug)]
pub(super) struct BackgroundUpkeep {
    signal: Arc<UpkeepSignal>,
    worker: Arc<MaintenanceWorker>,
    thread: std::thread::JoinHandle<()>,
    drainer: std::thread::JoinHandle<()>,
}

impl UpkeepSignal {
    fn lock(&self) -> MutexGuard<'_, UpkeepState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Request one upkeep cycle. Returns at once while `debt()` stays below
    /// the installed hard bound; otherwise waits for completed cycles until
    /// it does, re-requesting only after a completed cycle left it at bound.
    pub(in crate::checkpoint) fn wake(
        &self,
        request: &ExecutionRequest<'_, '_>,
        debt: impl Fn() -> u64,
    ) -> Result<(), Denial> {
        let Some(mut seen) = self.request()? else {
            return Ok(());
        };
        let mut unrelieved = 0;
        loop {
            if debt() < self.hard {
                return Ok(());
            }
            if unrelieved == FAILED_CYCLES_BEFORE_REFUSAL {
                return Err(Denial::Maintenance(Maintenance::BackpressureExceeded));
            }
            let mut state = self.lock();
            if !Self::serving(&state)? {
                return Ok(());
            }
            // Requested under the same lock that reads the count, so a cycle
            // that starts after this point always completes past `seen`.
            if state.completed_cycles != seen {
                state.requested = true;
                self.wake.notify_one();
                seen = state.completed_cycles;
            }
            while state.completed_cycles == seen && Self::serving(&state)? {
                request.consult().map_err(Denial::Execution)?;
                (state, _) = self
                    .completed
                    .wait_timeout(state, BACKPRESSURE_POLL)
                    .unwrap_or_else(|error| error.into_inner());
            }
            if !Self::serving(&state)? {
                return Ok(());
            }
            unrelieved = if state.last_cycle_relieved {
                0
            } else {
                unrelieved + 1
            };
        }
    }

    /// Raises the request flag and returns the completed-cycle count it was
    /// raised at; `None` once retirement owns the remainder.
    fn request(&self) -> Result<Option<u64>, Denial> {
        let mut state = self.lock();
        if !Self::serving(&state)? {
            return Ok(None);
        }
        state.requested = true;
        self.wake.notify_one();
        Ok(Some(state.completed_cycles))
    }

    /// Retirement: every thread and parked writer observes `stopping`.
    fn stop(&self) {
        let mut state = self.lock();
        state.stopping = true;
        self.wake.notify_all();
        self.drain_wake.notify_all();
        self.completed.notify_all();
    }

    pub(in crate::checkpoint) fn check_health(&self) -> Result<(), Denial> {
        self.lock()
            .failure
            .map_or(Ok(()), |failure| Err(failure.denial()))
    }

    /// A failed worker refuses; a clean retirement leaves the rest to close.
    fn serving(state: &UpkeepState) -> Result<bool, Denial> {
        if let Some(failure) = state.failure {
            return Err(failure.denial());
        }
        Ok(!state.stopping && !state.exited)
    }
}

impl BackgroundUpkeep {
    /// Control allocations beyond the shared worker stack bill.
    pub(super) fn control_layout() -> Option<std::alloc::Layout> {
        let signal = std::alloc::Layout::new::<[usize; 2]>()
            .extend(std::alloc::Layout::new::<UpkeepSignal>())
            .ok()?
            .0;
        let task =
            std::alloc::Layout::new::<(Arc<UpkeepSignal>, Arc<MaintenanceWorker>, UpkeepSource)>();
        let handle = std::alloc::Layout::new::<std::thread::JoinHandle<()>>();
        Some(
            signal
                .extend(task)
                .ok()?
                .0
                .extend(handle)
                .ok()?
                .0
                .extend(backlog_drain::control_layout()?)
                .ok()?
                .0
                .pad_to_align(),
        )
    }

    /// Starts the drainer, then the upkeep thread; a drainer left without
    /// its upkeep thread is stopped and joined before the refusal.
    pub(super) fn start(
        worker: Arc<MaintenanceWorker>,
        source: UpkeepSource,
        hard: u64,
        drain: CommittedBacklogDrainLease,
    ) -> Result<Self, Denial> {
        let signal = Arc::new(UpkeepSignal {
            state: Mutex::default(),
            wake: Condvar::new(),
            drain_wake: Condvar::new(),
            completed: Condvar::new(),
            hard,
        });
        let drainer = backlog_drain::start(&signal, source.backlog(), drain)?;
        let thread = match Self::start_upkeep(&signal, &worker, source) {
            Ok(thread) => thread,
            Err(refused) => {
                signal.stop();
                let _ = drainer.join();
                return Err(refused);
            }
        };
        Ok(Self {
            signal,
            worker,
            thread,
            drainer,
        })
    }

    // Sanctioned category: Home automatic checkpoint isolation. Source item:
    // BackgroundUpkeep::start_upkeep. Exactly one persistent thread per
    // installed Home; retirement joins it before the close capture.
    #[expect(
        clippy::disallowed_methods,
        reason = "Home upkeep: one persistent Host-funded worker runs due checkpoints off the commit path and is joined at retirement"
    )]
    fn start_upkeep(
        signal: &Arc<UpkeepSignal>,
        worker: &Arc<MaintenanceWorker>,
        source: UpkeepSource,
    ) -> Result<std::thread::JoinHandle<()>, Denial> {
        std::thread::Builder::new()
            .stack_size(WORKER_STACK_BYTES)
            .spawn({
                let signal = signal.clone();
                let worker = worker.clone();
                move || serve(&signal, &worker, &source)
            })
            .map_err(|cause| Denial::Maintenance(Maintenance::WorkerCreation(cause.kind())))
    }

    pub(super) fn signal(&self) -> Arc<UpkeepSignal> {
        self.signal.clone()
    }

    /// Stop and join both threads. Clean retirement drains the in-flight
    /// cycle and drain turn; `cancel` (abnormal drop) stops the cycle at its
    /// next poll instead. A drain turn is a bounded publication and finishes.
    pub(super) fn retire(self, cancel: bool) -> Option<UpkeepFailure> {
        let Self {
            signal,
            worker,
            thread,
            drainer,
        } = self;
        signal.stop();
        if cancel {
            worker.cancel();
        }
        // One of the threads itself released the last Home owner: both are
        // past their final turn and exit without touching the Home again.
        let current = std::thread::current().id();
        if thread.thread().id() == current || drainer.thread().id() == current {
            return None;
        }
        let mut panicked = false;
        for joined in [thread.join(), drainer.join()] {
            if let Err(payload) = joined {
                contain(move || drop(payload));
                panicked = true;
            }
        }
        if panicked {
            return Some(UpkeepFailure::WorkerPanicked);
        }
        signal.lock().failure
    }
}

/// Publishes the thread's exit however `serve` leaves, unwinding included,
/// so a parked writer never waits on a thread that is gone. Soft-bound
/// backlog publication belongs to the drainer until then: it is stopped and
/// has released the drain lease first, so whoever observes the exit finds
/// commits publishing the backlog inline again.
struct ExitNotice<'a> {
    signal: &'a UpkeepSignal,
    failure: Option<UpkeepFailure>,
}
impl Drop for ExitNotice<'_> {
    fn drop(&mut self) {
        let mut state = self.signal.lock();
        state.upkeep_exiting = true;
        self.signal.drain_wake.notify_all();
        while !state.drain_exited {
            state = self
                .signal
                .completed
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
        state.exited = true;
        let failure = if std::thread::panicking() {
            Some(UpkeepFailure::WorkerPanicked)
        } else {
            self.failure
        };
        state.failure = state.failure.or(failure);
        self.signal.completed.notify_all();
    }
}

fn serve(signal: &UpkeepSignal, worker: &MaintenanceWorker, source: &UpkeepSource) {
    let mut exit = ExitNotice {
        signal,
        failure: None,
    };
    loop {
        let mut state = signal.lock();
        // A terminal failure the drainer recorded ends upkeep too.
        while !state.requested && !state.stopping && state.failure.is_none() {
            state = signal
                .wake
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
        if state.stopping || state.failure.is_some() {
            break;
        }
        state.requested = false;
        #[cfg(test)]
        let inject_panic = std::mem::take(&mut state.panic_next_cycle);
        #[cfg(test)]
        let hold = std::mem::take(&mut state.hold_next_cycle);
        drop(state);
        // Weak parts: between cycles the thread keeps no Home owner alive.
        let Some(operation) = source.operation() else {
            break;
        };
        #[cfg(test)]
        if hold {
            signal.lock().holding = true;
            while !worker.is_cancelled() {
                std::thread::yield_now();
            }
        }
        let mut cycle = None;
        contain(|| {
            #[cfg(test)]
            assert!(!inject_panic, "injected upkeep cycle panic");
            cycle = Some(worker.advance_inline(&operation));
        });
        drop(operation);
        let Some(result) = cycle else {
            exit.failure = Some(UpkeepFailure::WorkerPanicked);
            break;
        };
        if matches!(
            result,
            Err(Denial::Maintenance(Maintenance::CommittedBacklog(
                PhysicalCommittedBacklogFailure::PublicationStopped,
            )))
        ) {
            exit.failure = Some(UpkeepFailure::PublicationStopped);
            break;
        }
        let mut state = signal.lock();
        state.completed_cycles = state.completed_cycles.wrapping_add(1);
        state.last_cycle_relieved = matches!(result, Ok(Some(_)));
        signal.completed.notify_all();
    }
}
