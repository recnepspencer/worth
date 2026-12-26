//! The scope a producer's callback runs in. A producer's inputs are what it
//! read through the [`Confined`](crate::Confined) or
//! [`ProducerReads`](crate::ProducerReads) it was handed: a snapshot it
//! captured is an input nothing tracked, so its answer would outlive a
//! change to it. While a callback runs, every read of a home's snapshots
//! from its thread, or from a helper running a piece of its
//! [`Work`](crate::Work), refuses with [`Error::UnconfinedRead`], and the
//! callback refuses with it even where it handled the refusal.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_exec::HelperThreads;

use crate::Error;

#[derive(Default)]
pub(crate) struct Settlement {
    /// How many callbacks run, so a read outside all of them takes no lock.
    running: AtomicUsize,
    callbacks: Mutex<Vec<Callback>>,
    pub(crate) helpers: HelperThreads,
}

struct Callback {
    thread: std::thread::ThreadId,
    /// It read a snapshot it was not handed.
    strayed: bool,
}

impl Settlement {
    fn callbacks(&self) -> MutexGuard<'_, Vec<Callback>> {
        self.callbacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `callback` as a producer's. A read it made of a snapshot it was
    /// not handed is its answer, whatever it answered.
    pub(crate) fn confine<R, E>(
        &self,
        refused: impl FnOnce(Error) -> E,
        callback: impl FnOnce() -> Result<R, E>,
    ) -> Result<R, E> {
        let thread = std::thread::current().id();
        self.callbacks().push(Callback {
            thread,
            strayed: false,
        });
        self.running.fetch_add(1, Ordering::Release);
        let mut scope = Scope {
            settlement: self,
            thread,
            left: false,
        };
        let answer = callback();
        match scope.leave() {
            true => Err(refused(Error::UnconfinedRead)),
            false => answer,
        }
    }

    /// Refuses a snapshot read made inside a producer's callback.
    pub(crate) fn check(&self) -> Result<(), Error> {
        // A callback's own thread and its helpers all see it running.
        if self.running.load(Ordering::Acquire) == 0 {
            return Ok(());
        }
        let mut at = std::thread::current().id();
        let mut callbacks = self.callbacks();
        loop {
            let within = (callbacks.iter_mut().rev()).find(|callback| callback.thread == at);
            if let Some(callback) = within {
                callback.strayed = true;
                return Err(Error::UnconfinedRead);
            }
            match self.helpers.caller_of(at) {
                Some(caller) => at = caller,
                None => return Ok(()),
            }
        }
    }
}

/// One running callback, ended on unwinding too.
struct Scope<'a> {
    settlement: &'a Settlement,
    thread: std::thread::ThreadId,
    left: bool,
}

impl Scope<'_> {
    /// Ends the callback; answers whether it strayed.
    fn leave(&mut self) -> bool {
        if std::mem::replace(&mut self.left, true) {
            return false;
        }
        let mut callbacks = self.settlement.callbacks();
        let at = callbacks.iter().rposition(|c| c.thread == self.thread);
        let strayed = at.is_some_and(|at| callbacks.remove(at).strayed);
        self.settlement.running.fetch_sub(1, Ordering::Release);
        strayed
    }
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        self.leave();
    }
}
