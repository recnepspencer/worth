//! A helper inherits the scope enclosing its fork. The caller can enter
//! other scopes while running sibling items, after the fork.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

/// Threads running pieces of [reported](crate::Work::reporting) work and
/// the lexical scopes shared by those pieces.
#[derive(Clone, Debug, Default)]
pub struct HelperThreads(Arc<Running>);

#[derive(Debug, Default)]
struct Running {
    scopes: AtomicUsize,
    frames: Mutex<Vec<Frame>>,
}

#[derive(Debug)]
struct Frame {
    thread: ThreadId,
    caller: Option<ThreadId>,
    mark: Option<Arc<AtomicBool>>,
}

impl HelperThreads {
    fn frames(&self) -> MutexGuard<'_, Vec<Frame>> {
        self.0.frames.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread `helper` runs a piece for now, if it runs one.
    pub fn caller_of(&self, helper: ThreadId) -> Option<ThreadId> {
        self.frames()
            .iter()
            .rev()
            .filter(|f| f.thread == helper)
            .find_map(|f| f.caller)
    }

    fn current(&self, thread: ThreadId) -> Option<Arc<AtomicBool>> {
        if self.0.scopes.load(Ordering::Acquire) == 0 {
            return None;
        }
        self.frames()
            .iter()
            .rev()
            .find(|f| f.thread == thread)?
            .mark
            .clone()
    }

    /// Runs a scope and reports whether it or one of its helpers marked it.
    /// A nested scope has its own mark.
    pub fn scoped<R>(&self, run: impl FnOnce() -> R) -> (R, bool) {
        let thread = thread::current().id();
        let mark = Arc::new(AtomicBool::new(false));
        self.frames().push(Frame {
            thread,
            caller: None,
            mark: Some(mark.clone()),
        });
        self.0.scopes.fetch_add(1, Ordering::Release);
        let _ended = Ended(self, thread);
        (run(), mark.load(Ordering::Acquire))
    }

    /// Marks the innermost enclosing scope, if any.
    pub fn mark_scope(&self) -> bool {
        let Some(mark) = self.current(thread::current().id()) else {
            return false;
        };
        mark.store(true, Ordering::Release);
        true
    }
}

pub(crate) struct Handoff {
    threads: Option<HelperThreads>,
    caller: ThreadId,
    mark: Option<Arc<AtomicBool>>,
}

impl Handoff {
    pub(crate) fn new(threads: Option<HelperThreads>) -> Self {
        let caller = thread::current().id();
        let mark = threads.as_ref().and_then(|t| t.current(caller));
        Self {
            threads,
            caller,
            mark,
        }
    }

    pub(crate) fn help<R>(&self, piece: impl FnOnce() -> R) -> R {
        let Some(threads) = &self.threads else {
            return piece();
        };
        let thread = thread::current().id();
        if thread == self.caller {
            return piece();
        }
        threads.frames().push(Frame {
            thread,
            caller: Some(self.caller),
            mark: self.mark.clone(),
        });
        let _ended = Ended(threads, thread);
        piece()
    }
}

/// Pop in lexical order even when another thread finishes first or unwinds.
struct Ended<'a>(&'a HelperThreads, ThreadId);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        let Self(threads, thread) = self;
        let mut frames = threads.frames();
        if let Some(at) = frames.iter().rposition(|f| f.thread == *thread)
            && frames.remove(at).caller.is_none()
        {
            threads.0.scopes.fetch_sub(1, Ordering::Release);
        }
    }
}
