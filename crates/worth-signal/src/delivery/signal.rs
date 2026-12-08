//! Dirty callbacks: each runs on the thread that delivers its wake, never
//! re-enters itself, and never loses a wake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

type Callback = dyn Fn() + Send + Sync;

/// One subscriber's dirty callback. A wake raised while the callback runs,
/// on that thread or another, makes the running call go round once more
/// instead of starting a second, nested one.
pub(crate) struct DirtySignal {
    callback: Box<Callback>,
    running: AtomicBool,
    again: AtomicBool,
}

impl DirtySignal {
    pub(crate) fn new(callback: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            callback: Box::new(callback),
            running: AtomicBool::new(false),
            again: AtomicBool::new(false),
        })
    }

    fn raise(&self) {
        // Released so the run that takes this wake sees every write the
        // publisher made before raising it.
        self.again.store(true, Ordering::Release);
        loop {
            if self.running.swap(true, Ordering::Acquire) {
                return;
            }
            while self.again.swap(false, Ordering::AcqRel) {
                (self.callback)();
            }
            self.running.store(false, Ordering::Release);
            if !self.again.load(Ordering::Acquire) {
                return;
            }
        }
    }
}

/// Dirty callbacks a publish owes. Deliver them with [`Wakes::notify`]
/// once nothing the callbacks may need is held: a callback may read the
/// window, or publish into it.
#[must_use = "a dirty callback runs only when its wake is delivered"]
pub struct Wakes(pub(crate) Vec<Arc<DirtySignal>>);

impl Wakes {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Runs each owed callback.
    pub fn notify(self) {
        for signal in self.0 {
            signal.raise();
        }
    }
}
