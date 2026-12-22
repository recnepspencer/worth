//! What a request owes for answers computed on runs that have not counted.
//! A batch runs demands ahead of their turn. What such a run publishes, any
//! demand may find in the memo, also one a serial loop runs before it or
//! instead of it. Found for free, it would let the request go on past a
//! budget that stops the serial loop.
//!
//! So once its runs have ended, a batch owes for all they published, and
//! settles them in demand order. A run counts if it found nothing still owed
//! and published nothing an earlier one has paid for since. Any other runs
//! again, in its turn, and computes what it finds owed. What a refusal keeps
//! from its turn stays owed for the rest of the request.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_exec::{ChargedBytes, WorkLedger};

/// The identities of readings, as `Call::enter` names them.
type Readings = BTreeSet<[u8; 32]>;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The dues one top-level reading and everything below it share.
#[derive(Clone, Default)]
pub(super) struct Dues {
    owed: Arc<Mutex<Readings>>,
    /// The runs this call is part of, outermost first.
    runs: Vec<Run>,
}

/// What the latest run of one demand did with the memo, itself and below.
#[derive(Clone, Default)]
pub(super) struct Run(Arc<Mutex<Record>>);

#[derive(Default)]
struct Record {
    published: Readings,
    found: Readings,
    /// It charged nothing and found nothing owed, so neither does anyone owe
    /// for what it published.
    free: bool,
}

impl Run {
    pub(super) fn spent(&self, spent: WorkLedger) {
        lock(&self.0).free = spent.work_units() == 0 && spent.charged_bytes() == ChargedBytes::ZERO;
    }
}

impl Dues {
    /// What the demands of `run` inherit as it starts, or starts over.
    pub(super) fn start(&self, run: &Run) -> Self {
        *lock(&run.0) = Record::default();
        let mut dues = self.clone();
        dues.runs.push(run.clone());
        dues
    }

    /// Settles the `ahead` runs of one batch. The answer is asked about them
    /// in demand order, from the first, after they have all ended.
    pub(super) fn settling(&self, mut ahead: Vec<Run>) -> impl FnMut(&Run) -> bool + Send + '_ {
        move |run| {
            self.owe(&std::mem::take(&mut ahead));
            self.counts(run)
        }
    }

    /// Owes for what `runs` published. An answer that rests on one still
    /// owed is owed too, though the run that gave it charged nothing.
    fn owe(&self, runs: &[Run]) {
        let mut owed = lock(&self.owed);
        let mut grew = true;
        while grew {
            grew = false;
            for run in runs {
                let mut record = lock(&run.0);
                record.free &= record.found.is_disjoint(&owed);
                if !record.free {
                    let before = owed.len();
                    owed.extend(&record.published);
                    grew |= owed.len() > before;
                }
            }
        }
    }

    /// Whether `run` did what it does in its turn. If so, it has paid.
    fn counts(&self, run: &Run) -> bool {
        let (mut owed, record) = (lock(&self.owed), lock(&run.0));
        let unpaid = |reading| owed.contains(reading) && !record.published.contains(reading);
        if record.found.iter().any(unpaid) {
            return false;
        }
        if record.free {
            return true;
        }
        if !record.published.is_subset(&owed) {
            return false;
        }
        owed.retain(|reading| !record.published.contains(reading));
        true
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

    /// `reading` was computed for later demands to find, which pays any debt
    /// it carried.
    pub(super) fn published(&self, reading: [u8; 32], due: Option<Due>) {
        if let Some(mut due) = due {
            due.reading = None;
        }
        for run in &self.runs {
            lock(&run.0).published.insert(reading);
        }
    }

    /// The memo answered `reading`.
    pub(super) fn found(&self, reading: [u8; 32]) {
        for run in &self.runs {
            lock(&run.0).found.insert(reading);
        }
    }
}

/// A debt being paid. Dropped before the reading was published, because its
/// budget refused or its callback answered over a refusal, it is owed again.
pub(super) struct Due {
    reading: Option<[u8; 32]>,
    owed: Arc<Mutex<Readings>>,
}

impl Drop for Due {
    fn drop(&mut self) {
        if let Some(reading) = self.reading {
            lock(&self.owed).insert(reading);
        }
    }
}
