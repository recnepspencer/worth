//! A job snapshot follows the piece currently running its callback.
//! Ordered pieces report refusals only on adoption, so discarded attempts
//! vanish. Synchronous nested scopes share their enclosing piece's observations.

use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, ThreadId};

use crate::Error;

#[derive(Debug, Default)]
struct Observed {
    count: u64,
    stop: Option<Error>,
}

#[derive(Debug, Default)]
struct Pieces {
    root: Observed,
    active: Vec<(ThreadId, Observed)>,
}

impl Pieces {
    fn current(&mut self) -> &mut Observed {
        let id = thread::current().id();
        self.active
            .iter_mut()
            .rev()
            .find(|(owner, _)| *owner == id)
            .map_or(&mut self.root, |(_, piece)| piece)
    }
}

/// Observations for the executing piece and its settled descendants.
/// Compare readings around a synchronous callback on the same piece.
#[derive(Clone, Debug, Default)]
pub struct Refusals(OnceLock<Arc<Mutex<Pieces>>>);

impl Refusals {
    fn pieces(&self) -> std::sync::MutexGuard<'_, Pieces> {
        self.0
            .get_or_init(Arc::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn observe(&self) -> Self {
        // Only share an initialized observer. Unobserved children keep
        // their own state until adoption, even on the first refusal.
        self.0.get_or_init(Arc::default);
        self.clone()
    }

    /// Number of refusals observed here, including local scope refusals.
    pub fn seen(&self) -> u64 {
        self.pieces().current().count
    }

    /// First request stop observed by this piece. Nested limits are local.
    pub fn stop(&self) -> Option<Error> {
        self.pieces().current().stop
    }

    pub(crate) fn record(&self, stop: Option<Error>) {
        let mut pieces = self.pieces();
        let current = pieces.current();
        current.count = current.count.saturating_add(1);
        current.stop = current.stop.or(stop);
    }

    /// The caller catches callback unwinds inside this boundary.
    pub(crate) fn attempt<R>(&self, run: impl FnOnce() -> R) -> R {
        if self.0.get().is_none() {
            return run();
        }
        let id = thread::current().id();
        self.pieces().active.push((id, Observed::default()));
        let result = run();
        let mut pieces = self.pieces();
        if let Some(index) = pieces.active.iter().rposition(|(owner, _)| *owner == id) {
            pieces.active.remove(index);
        }
        result
    }
}
