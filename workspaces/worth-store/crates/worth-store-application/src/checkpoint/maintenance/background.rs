//! One persistent Home-owned upkeep thread runs due checkpoints off the commit path.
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
//! waits for completed cycles, never a wall clock, and refuses with
//! `BackpressureExceeded` once consecutive failed cycles leave the debt
//! unrelieved. One failure may be a commit that raced capture; the next cycle
//! runs while this writer is parked.
//! Retirement stops and joins the thread; a panicked cycle is kept as health
//! and refuses every later wake and the close capture.
use super::panic_boundary::contain;
use super::worker::{MaintenanceWorker, WORKER_STACK_BYTES};
use crate::checkpoint::operation::UpkeepSource;
use crate::{
    ApplicationHomeCheckpointDenial as Denial,
    ApplicationHomeCheckpointMaintenanceDenial as Maintenance,
};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Consecutive failed cycles a parked writer observes before refusing.
const FAILED_CYCLES_BEFORE_REFUSAL: u32 = 2;

#[derive(Debug, Default)]
struct UpkeepState {
    requested: bool,
    stopping: bool,
    exited: bool,
    panicked: bool,
    completed_cycles: u64,
    last_cycle_failed: bool,
    #[cfg(test)]
    panic_next_cycle: bool,
}

/// The commit-facing half: wake, backpressure and worker health.
#[derive(Debug, Default)]
pub(in crate::checkpoint) struct UpkeepSignal {
    state: Mutex<UpkeepState>,
    wake: Condvar,
    completed: Condvar,
}

/// The Home-owned half: the only handle that can stop and join the thread.
#[derive(Debug)]
pub(super) struct BackgroundUpkeep {
    signal: Arc<UpkeepSignal>,
    worker: Arc<MaintenanceWorker>,
    thread: std::thread::JoinHandle<()>,
}

impl UpkeepSignal {
    fn lock(&self) -> MutexGuard<'_, UpkeepState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Request one upkeep cycle. Returns at once while `debt()` stays below
    /// `hard`; otherwise waits for completed cycles until it does.
    pub(in crate::checkpoint) fn wake(
        &self,
        debt: impl Fn() -> u64,
        hard: u64,
    ) -> Result<(), Denial> {
        if !self.request()? || debt() < hard {
            return Ok(());
        }
        let mut failed_cycles = 0;
        loop {
            let mut state = self.lock();
            if !Self::serving(&state)? {
                return Ok(());
            }
            // Requested under the same lock that reads the count, so a cycle
            // that starts after this point always completes past `seen`.
            state.requested = true;
            self.wake.notify_one();
            let seen = state.completed_cycles;
            while state.completed_cycles == seen && Self::serving(&state)? {
                state = self
                    .completed
                    .wait(state)
                    .unwrap_or_else(|error| error.into_inner());
            }
            if !Self::serving(&state)? {
                return Ok(());
            }
            let failed = state.last_cycle_failed;
            drop(state);
            if debt() < hard {
                return Ok(());
            }
            failed_cycles = if failed { failed_cycles + 1 } else { 0 };
            if failed_cycles == FAILED_CYCLES_BEFORE_REFUSAL {
                return Err(Denial::Maintenance(Maintenance::BackpressureExceeded));
            }
        }
    }

    /// Raises the request flag; false once retirement owns the remainder.
    fn request(&self) -> Result<bool, Denial> {
        let mut state = self.lock();
        if !Self::serving(&state)? {
            return Ok(false);
        }
        state.requested = true;
        self.wake.notify_one();
        Ok(true)
    }

    /// A panicked worker refuses; a retiring one leaves the rest to close.
    fn serving(state: &UpkeepState) -> Result<bool, Denial> {
        if state.panicked {
            return Err(Denial::Maintenance(Maintenance::WorkerPanicked));
        }
        Ok(!state.stopping && !state.exited)
    }

    #[cfg(test)]
    pub(in crate::checkpoint) fn panic_next_cycle(&self) {
        self.lock().panic_next_cycle = true;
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
                .pad_to_align(),
        )
    }

    // Sanctioned category: Home automatic checkpoint isolation. Source item:
    // BackgroundUpkeep::start. Exactly one persistent thread per installed
    // Home; retirement joins it before the close capture.
    #[expect(
        clippy::disallowed_methods,
        reason = "Home upkeep: one persistent Host-funded worker runs due checkpoints off the commit path and is joined at retirement"
    )]
    pub(super) fn start(
        worker: Arc<MaintenanceWorker>,
        source: UpkeepSource,
    ) -> Result<Self, Denial> {
        let signal = Arc::new(UpkeepSignal::default());
        let thread = std::thread::Builder::new()
            .stack_size(WORKER_STACK_BYTES)
            .spawn({
                let signal = signal.clone();
                let worker = worker.clone();
                move || serve(&signal, &worker, &source)
            })
            .map_err(|cause| Denial::Maintenance(Maintenance::WorkerCreation(cause.kind())))?;
        Ok(Self {
            signal,
            worker,
            thread,
        })
    }

    pub(super) fn signal(&self) -> Arc<UpkeepSignal> {
        self.signal.clone()
    }

    /// Stop and join. Clean retirement drains the in-flight cycle; `cancel`
    /// (abnormal drop) stops it at its next poll instead.
    pub(super) fn retire(self, cancel: bool) -> Result<(), Denial> {
        let Self {
            signal,
            worker,
            thread,
        } = self;
        {
            let mut state = signal.lock();
            state.stopping = true;
            signal.wake.notify_all();
            signal.completed.notify_all();
        }
        if cancel {
            worker.cancel();
        }
        // The upkeep thread itself released the last Home owner: it is past
        // its final cycle and exits without touching the Home again.
        if thread.thread().id() == std::thread::current().id() {
            return Ok(());
        }
        let joined = thread.join();
        let panicked = joined.is_err() || signal.lock().panicked;
        if let Err(payload) = joined {
            contain(move || drop(payload));
        }
        if panicked {
            return Err(Denial::Maintenance(Maintenance::WorkerPanicked));
        }
        Ok(())
    }
}

fn serve(signal: &UpkeepSignal, worker: &MaintenanceWorker, source: &UpkeepSource) {
    loop {
        let mut state = signal.lock();
        while !state.requested && !state.stopping {
            state = signal
                .wake
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
        if state.stopping {
            break;
        }
        state.requested = false;
        #[cfg(test)]
        let inject_panic = std::mem::take(&mut state.panic_next_cycle);
        drop(state);
        // Weak parts: between cycles the thread keeps no Home owner alive.
        let Some(operation) = source.operation() else {
            break;
        };
        let mut cycle = None;
        contain(|| {
            #[cfg(test)]
            assert!(!inject_panic, "injected upkeep cycle panic");
            cycle = Some(worker.advance_inline(&operation));
        });
        drop(operation);
        let mut state = signal.lock();
        state.completed_cycles = state.completed_cycles.wrapping_add(1);
        match cycle {
            Some(result) => state.last_cycle_failed = result.is_err(),
            None => state.panicked = true,
        }
        signal.completed.notify_all();
        if state.panicked {
            break;
        }
    }
    signal.lock().exited = true;
    signal.completed.notify_all();
}
