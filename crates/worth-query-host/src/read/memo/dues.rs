//! What a request owes for answers computed on runs that did not count. A
//! batch runs demands ahead of their turn and throws a run away, with its
//! charges, when its turn comes with less left to spend. What that run
//! computed is in the memo by then. Finding it there for free would let the
//! request go on past a budget that stops a serial one, so the request
//! computes each such answer once more, where it counts.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The identities of readings, as `Call::enter` names them.
type Readings = Arc<Mutex<BTreeSet<[u8; 32]>>>;

fn lock(readings: &Readings) -> MutexGuard<'_, BTreeSet<[u8; 32]>> {
    readings.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The dues one top-level reading and everything below it share.
#[derive(Clone, Default)]
pub(super) struct Dues {
    owed: Readings,
    /// The runs this call is part of, outermost first.
    runs: Vec<Run>,
}

/// What the latest run of one demand computed, itself and below.
#[derive(Clone, Default)]
pub(super) struct Run(Readings);

impl Dues {
    /// Starts `run` over: what it computed before did not count.
    pub(super) fn restart(&self, run: &Run) -> Self {
        self.discard(run);
        let mut dues = self.clone();
        dues.runs.push(run.clone());
        dues
    }

    pub(super) fn discard(&self, run: &Run) {
        let computed = std::mem::take(&mut *lock(&run.0));
        lock(&self.owed).extend(computed);
    }

    /// The debt `reading` carries, if it must be computed although the memo
    /// may answer it.
    pub(super) fn collect(&self, reading: [u8; 32]) -> Option<Due> {
        let owed = lock(&self.owed).remove(&reading);
        owed.then(|| Due {
            reading: Some(reading),
            owed: self.owed.clone(),
        })
    }

    /// `reading` was computed, and with it any debt it carried is paid.
    pub(super) fn computed(&self, reading: [u8; 32], due: Option<Due>) {
        if let Some(mut due) = due {
            due.reading = None;
        }
        for run in &self.runs {
            lock(&run.0).insert(reading);
        }
    }
}

/// A debt being paid. Dropped before the reading was computed, for instance
/// because its budget refused, it is owed again.
pub(super) struct Due {
    reading: Option<[u8; 32]>,
    owed: Readings,
}

impl Drop for Due {
    fn drop(&mut self) {
        if let Some(reading) = self.reading {
            lock(&self.owed).insert(reading);
        }
    }
}
