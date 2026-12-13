//! Dirty callbacks: each runs on the thread that delivers its wake, never
//! re-enters itself, and never loses a wake.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

pub(super) type Callback = dyn Fn() + Send + Sync;

/// No run in progress.
const IDLE: u8 = 0;
/// A run in progress, with no wake since it last started the callback.
const RUNNING: u8 = 1;
/// A run in progress that owes the callback another call.
const AGAIN: u8 = 2;

/// One subscriber's dirty callback. A wake raised while the callback runs,
/// on that thread or another, makes the running call go round once more
/// instead of starting a second, nested one.
///
/// One atomic holds the whole state, so every raise and every finishing
/// run is ordered in its single modification order: a raise either starts a
/// run, or moves a run in progress to `AGAIN`, which that run observes when
/// it tries to finish. No wake can fall between the two.
#[derive(Clone)]
pub struct DirtySignal(Arc<Signal<Callback>>);

// Keep the callback and the atomic in one allocation, including for
// rebuild-only subscribers with no retained data or delivery cursor.
pub(super) struct Signal<F: ?Sized> {
    state: AtomicU8,
    callback: F,
}

/// Returns the signal to `IDLE` if the callback unwinds, so a later wake
/// can run it again.
struct Unwinding<'s>(Option<&'s AtomicU8>);

impl Drop for Unwinding<'_> {
    fn drop(&mut self) {
        if let Some(state) = self.0 {
            state.store(IDLE, Ordering::Release);
        }
    }
}

impl DirtySignal {
    /// A callback for consumers that rebuild on invalidation alone.
    pub fn new(callback: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Signal::new(callback))
    }

    /// Capture a wake now and notify after releasing the caller's locks.
    pub fn wake(&self) -> Wakes {
        Wakes(vec![self.0.clone()])
    }
}

impl Signal<Callback> {
    pub(super) fn new(callback: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Signal {
            state: AtomicU8::new(IDLE),
            callback,
        })
    }

    fn raise(&self) {
        // AcqRel: the run that takes this wake acquires every write the
        // publisher made before raising it.
        let mut seen = self.state.load(Ordering::Acquire);
        loop {
            let next = match seen {
                IDLE => RUNNING,
                RUNNING => AGAIN,
                _ => return,
            };
            match self
                .state
                .compare_exchange_weak(seen, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(IDLE) => return self.run(),
                Ok(_) => return,
                Err(current) => seen = current,
            }
        }
    }

    /// Calls the callback until no wake arrived during the last call.
    fn run(&self) {
        let mut guard = Unwinding(Some(&self.state));
        loop {
            (self.callback)();
            // Only this run leaves RUNNING or AGAIN, so the exchange fails
            // only because a wake moved RUNNING to AGAIN.
            match self
                .state
                .compare_exchange(RUNNING, IDLE, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(_) => self.state.store(RUNNING, Ordering::Release),
            }
        }
        guard.0 = None;
    }
}

/// Dirty callbacks a publish owes. Deliver them with [`Wakes::notify`]
/// once nothing the callbacks may need is held: a callback may read the
/// window, or publish into it.
#[must_use = "a dirty callback runs only when its wake is delivered"]
pub struct Wakes(pub(super) Vec<Arc<Signal<Callback>>>);

impl Wakes {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Runs every owed callback before propagating the first panic.
    pub fn notify(self) {
        let mut result = Ok(());
        for signal in self.0 {
            result = result.and(catch_unwind(AssertUnwindSafe(|| signal.raise())));
        }
        if let Err(failure) = result {
            resume_unwind(failure);
        }
    }
}
