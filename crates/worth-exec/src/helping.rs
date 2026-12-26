//! Which thread each running helper works for, for an owner that must hold
//! a helper to what its caller may do.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ThreadId};

/// The helpers now running a piece of any work
/// [reported](crate::Work::reporting) here, each with the thread that
/// handed it the piece. A thread started any other way is unknown to it.
#[derive(Clone, Debug, Default)]
pub struct HelperThreads(Arc<Mutex<Vec<(ThreadId, ThreadId)>>>);

impl HelperThreads {
    /// The thread `helper` runs a piece for now, if it runs one.
    pub fn caller_of(&self, helper: ThreadId) -> Option<ThreadId> {
        let running = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = running.iter().rev().find(|(at, _)| *at == helper);
        entry.map(|(_, caller)| *caller)
    }
}

/// One fork's pieces, handed by the thread that made it to its helpers.
pub(crate) struct Handoff {
    threads: Option<HelperThreads>,
    caller: ThreadId,
}

impl Handoff {
    pub(crate) fn new(threads: Option<HelperThreads>) -> Self {
        Self {
            threads,
            caller: thread::current().id(),
        }
    }

    /// Runs `piece` as the caller's helper.
    pub(crate) fn help<R>(&self, piece: impl FnOnce() -> R) -> R {
        let Some(threads) = &self.threads else {
            return piece();
        };
        let helper = thread::current().id();
        if helper == self.caller {
            return piece();
        }
        let running = || threads.0.lock().unwrap_or_else(PoisonError::into_inner);
        running().push((helper, self.caller));
        let _ended = Ended(threads, helper);
        piece()
    }
}

/// Forgets a helper once its piece ends, unwinding included.
struct Ended<'a>(&'a HelperThreads, ThreadId);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        let mut running = (self.0 .0).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = running.iter().rposition(|(helper, _)| *helper == self.1) {
            running.swap_remove(at);
        }
    }
}
