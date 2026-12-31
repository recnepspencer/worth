//! Counters exist only for selections requested by the operator. The key
//! never escapes and retains neither inputs nor field values.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use worth_id::CommitId;
use worth_relational::{AttemptScope, SettlementCounts, SettlementStats};

use crate::Error;

/// Structural work since the operator first sampled this selection. A
/// sample remembers which counters it was taken from, so
/// [`since`](Self::since) subtracts only one that they gave.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct ProducerStats {
    /// Work by settlement scope, including completed memo callbacks.
    pub settlement: SettlementCounts,
    /// Released reusable answers, including persisted and coalesced hits.
    pub memo_hits: u64,
    /// Reusable requests that invoked the callback.
    pub memo_misses: u64,
    /// Which counters gave this sample. `None` for a difference, which
    /// belongs to none.
    pub origin: Option<SampleOrigin>,
}

/// Equal when every count is, whichever counters gave them.
impl PartialEq for ProducerStats {
    fn eq(&self, other: &Self) -> bool {
        self.counts() == other.counts()
    }
}

/// The opaque identity of the counters a sample was taken from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SampleOrigin(Origin);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Origin {
    Settled(worth_relational::SampleOrigin),
    Memo(MemoOrigin),
}

/// One selection of one open home's memo, between two resets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MemoOrigin {
    book: u64,
    selection: Selection,
}

impl ProducerStats {
    pub fn settled(sample: SettlementStats) -> Self {
        Self {
            settlement: sample.counts,
            origin: Some(SampleOrigin(Origin::Settled(sample.origin))),
            ..Self::default()
        }
    }

    fn counts(&self) -> (SettlementCounts, u64, u64) {
        let Self {
            settlement,
            memo_hits,
            memo_misses,
            origin: _,
        } = *self;
        (settlement, memo_hits, memo_misses)
    }

    /// What happened between `before` and this sample, or between two such
    /// differences. Refused for samples of two homes, one an environment fork
    /// of the other or not, of two selections or of two sides of a reset,
    /// and for a `before` that is the later one.
    pub fn since(self, before: Self) -> Result<Self, Error> {
        if self.origin != before.origin {
            return Err(incomparable("they count different things"));
        }
        self.less(before)
            .ok_or(incomparable("the earlier one counts more"))
    }

    fn less(self, before: Self) -> Option<Self> {
        Some(Self {
            settlement: self.settlement.checked_sub(before.settlement)?,
            memo_hits: self.memo_hits.checked_sub(before.memo_hits)?,
            memo_misses: self.memo_misses.checked_sub(before.memo_misses)?,

            origin: None,
        })
    }
}

fn incomparable(why: &'static str) -> Error {
    Error::unsupported("a difference of two samples", why)
}

pub type Selection = (&'static str, [u8; 32], CommitId, Option<[u8; 32]>);

/// A sampled callback can finish before its enclosing question or preview
/// is released. Until then a stop, unwind or failed fence discards its work.
pub struct Completion {
    store: Weak<Mutex<super::MemoStore>>,
    scope: AttemptScope,
    origin: SampleOrigin,
}

impl Completion {
    pub fn new(
        store: &Arc<Mutex<super::MemoStore>>,
        scope: AttemptScope,
        origin: SampleOrigin,
    ) -> Self {
        Self {
            store: Arc::downgrade(store),
            scope,
            origin,
        }
    }

    pub fn release(mut self) {
        self.store = Weak::new();
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let SampleOrigin(Origin::Memo(origin)) = self.origin else {
            return;
        };
        if let Ok(mut memo) = store.lock()
            && let Some(stats) = memo.samples.get_mut(&origin.selection)
            && stats.origin == Some(self.origin)
        {
            stats.settlement.attempts.of(self.scope).discarded += 1;
        }
    }
}

/// The counters of one open home's memo since they were last reset.
pub struct Samples {
    book: u64,
    counts: BTreeMap<Selection, ProducerStats>,
}

impl Samples {
    /// Counters no other home, and no earlier book of this one, shares.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            book: NEXT.fetch_add(1, Ordering::Relaxed),
            counts: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    pub fn sample(&mut self, selection: Selection) -> ProducerStats {
        let book = self.book;
        *(self.counts.entry(selection)).or_insert_with(|| ProducerStats {
            origin: Some(SampleOrigin(Origin::Memo(MemoOrigin { book, selection }))),
            ..ProducerStats::default()
        })
    }

    pub fn get_mut(&mut self, selection: &Selection) -> Option<&mut ProducerStats> {
        self.counts.get_mut(selection)
    }
}

pub use worth_home::ReadingStats;

impl Default for Samples {
    fn default() -> Self {
        Self::new()
    }
}
