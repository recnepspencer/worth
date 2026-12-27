//! What a request owes for answers computed on runs that have not counted:
//! the `stands` of [`Work::map_ordered_checked`](crate::Work::map_ordered_checked)
//! for runs that share a memo.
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
//!
//! The memo may evict an answer and a later run compute it again. Each time
//! is a publication of its own, with its own debt: paying for one pays for
//! those it replaced, never for the one that replaced it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{ChargedBytes, WorkLedger};

/// A reading's identity, and the number the memo gave one answer published
/// for it. Later ones are greater.
type Publication = ([u8; 32], u64);
type Publications = BTreeSet<Publication>;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The dues one top-level reading and everything below it share.
#[derive(Clone, Default)]
pub struct Dues {
    books: Arc<Mutex<Books>>,
    /// The runs this call is part of, outermost first.
    runs: Vec<BatchRun>,
}

#[derive(Default)]
struct Books {
    /// Each reading's first publication by a run of this request. It stands
    /// for the durable answer, which carries no number: a durable memo is
    /// not evicted, so whichever run pays first, later ones find it.
    first: BTreeMap<[u8; 32], u64>,
    owed: Publications,
}

/// What the latest run of one demand did with the memo, itself and below.
#[derive(Clone, Default)]
pub struct BatchRun(Arc<Mutex<Record>>);

#[derive(Default)]
struct Record {
    /// With the debts it took over by computing what was owed.
    published: Publications,
    found: Publications,
    /// It charged nothing and found nothing owed, so neither does anyone owe
    /// for what it published.
    free: bool,
}

impl BatchRun {
    /// Notes what the run had charged when it ended.
    pub fn spent(&self, spent: WorkLedger) {
        lock(&self.0).free = spent.work_units() == 0 && spent.charged_bytes() == ChargedBytes::ZERO;
    }
}

impl Dues {
    /// What the demands of `run` inherit as it starts, or starts over.
    pub fn start(&self, run: &BatchRun) -> Self {
        *lock(&run.0) = Record::default();
        let mut dues = self.clone();
        dues.runs.push(run.clone());
        dues
    }

    /// Settles the `ahead` runs of one batch. The answer is asked about them
    /// in demand order, from the first, after they have all ended.
    pub fn settling(&self, mut ahead: Vec<BatchRun>) -> impl FnMut(&BatchRun) -> bool + Send + '_ {
        move |run| {
            self.owe(&std::mem::take(&mut ahead));
            self.counts(run)
        }
    }

    /// Owes for what `runs` published. An answer that rests on one still
    /// owed is owed too, though the run that gave it charged nothing.
    fn owe(&self, runs: &[BatchRun]) {
        let owed = &mut lock(&self.books).owed;
        let mut grew = true;
        while grew {
            grew = false;
            for run in runs {
                let mut record = lock(&run.0);
                record.free &= record.found.is_disjoint(owed);
                if !record.free {
                    let before = owed.len();
                    owed.extend(&record.published);
                    grew |= owed.len() > before;
                }
            }
        }
    }

    /// Whether `run` did what it does in its turn. If so, it has paid.
    fn counts(&self, run: &BatchRun) -> bool {
        let (mut books, record) = (lock(&self.books), lock(&run.0));
        let owed = &mut books.owed;
        let unpaid = |found| owed.contains(found) && !record.published.contains(found);
        if record.found.iter().any(unpaid) {
            return false;
        }
        if record.free {
            return true;
        }
        if !record.published.is_subset(owed) {
            return false;
        }
        owed.retain(|&(reading, number)| {
            let since = (reading, number)..=(reading, u64::MAX);
            record.published.range(since).next().is_none()
        });
        true
    }

    /// The debt `reading` carries, if it must be computed although the memo
    /// may answer it.
    pub fn collect(&self, reading: [u8; 32]) -> Option<Due> {
        let owed = &mut lock(&self.books).owed;
        let every = (reading, 0)..=(reading, u64::MAX);
        let debts: Publications = owed.range(every).copied().collect();
        for debt in &debts {
            owed.remove(debt);
        }
        (!debts.is_empty()).then(|| Due {
            debts,
            books: self.books.clone(),
        })
    }

    /// An answer was computed for later demands to find, which pays any debt
    /// its reading carried.
    pub fn published(&self, publication: Publication, due: Option<Due>) {
        let mut paid = due.map_or_else(Publications::new, |mut due| std::mem::take(&mut due.debts));
        if self.runs.is_empty() {
            return;
        }
        let (reading, number) = publication;
        lock(&self.books).first.entry(reading).or_insert(number);
        paid.insert(publication);
        for run in &self.runs {
            lock(&run.0).published.extend(&paid);
        }
    }

    /// The memo answered `reading` with this very `publication`, whatever
    /// has replaced it since, or with a durable answer.
    pub fn found(&self, reading: [u8; 32], publication: Option<u64>) {
        let number = publication.or_else(|| lock(&self.books).first.get(&reading).copied());
        // Without one, no run of this request computed it.
        if let Some(number) = number {
            for run in &self.runs {
                lock(&run.0).found.insert((reading, number));
            }
        }
    }
}

/// Debts being paid. Dropped before the reading was published, because its
/// budget refused or its callback answered over a refusal, they are owed
/// again.
pub struct Due {
    debts: Publications,
    books: Arc<Mutex<Books>>,
}

impl Drop for Due {
    fn drop(&mut self) {
        if !self.debts.is_empty() {
            lock(&self.books).owed.append(&mut self.debts);
        }
    }
}
