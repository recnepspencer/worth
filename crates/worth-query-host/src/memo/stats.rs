//! Counters exist only for selections requested by the operator. The key
//! never escapes and retains neither inputs nor field values.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use worth_id::CommitId;
use worth_relational::{AttemptScope, Attempts, SettlementCounts, SettlementStats};

use crate::Error;

/// Structural work since the operator first sampled this selection. A
/// sample remembers which counters it was taken from, so
/// [`since`](Self::since) subtracts only one that they gave.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct ProducerStats {
    /// Callbacks completed for commits, or run by a memo of a committed
    /// snapshot. Replays contribute no executions.
    pub executions: u64,
    /// Callbacks completed for a preview, a merge being weighed, a gesture's
    /// frame or a private copy, or run by a memo of a preview. They landed
    /// nothing; [`attempts`](Self::attempts) tells them apart.
    pub preview_executions: u64,
    /// Distinct occupied addresses examined during membership changes.
    pub group_key_visits: u64,
    /// Net joins across the whole partition (unfiltered selection).
    pub component_joins: u64,
    /// Net splits across the whole partition (unfiltered selection).
    pub component_splits: u64,
    /// Member expansions and losing members enumerated, selectable by member ID.
    pub component_visits: u64,
    /// Settled outputs equal to their previous value.
    pub early_cutoffs: u64,
    /// Disjoint spatial regions or memo hits across commits.
    pub footprint_skips: u64,
    /// Spatial grid candidates before rank and exact overlap checks.
    pub probe_candidates: u64,
    /// Spatial rows returned after rank and exact overlap checks.
    pub probe_hits: u64,
    /// Full-branch directory scans executed to rebuild the footprint index.
    pub footprint_directory_scans: u64,
    /// Released reusable answers, including persisted and coalesced hits.
    pub memo_hits: u64,
    /// Reusable requests that invoked the callback.
    pub memo_misses: u64,
    /// What settlements did, by what each settled for.
    pub attempts: Attempts,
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
    pub(crate) fn settled(sample: SettlementStats) -> Self {
        let SettlementCounts {
            executions,
            preview_executions,
            group_key_visits,
            component_joins,
            component_splits,
            component_visits,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
            footprint_directory_scans,
            attempts,
        } = sample.counts;
        Self {
            executions,
            preview_executions,
            group_key_visits,
            component_joins,
            component_splits,
            component_visits,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
            footprint_directory_scans,
            attempts,
            origin: Some(SampleOrigin(Origin::Settled(sample.origin))),
            ..Self::default()
        }
    }

    fn counts(&self) -> ([u64; 13], Attempts) {
        let Self {
            executions,
            preview_executions,
            group_key_visits,
            component_joins,
            component_splits,
            component_visits,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
            footprint_directory_scans,
            memo_hits,
            memo_misses,
            attempts,
            origin: _,
        } = *self;
        let counts = [
            executions,
            preview_executions,
            group_key_visits,
            component_joins,
            component_splits,
            component_visits,
            early_cutoffs,
            footprint_skips,
            probe_candidates,
            probe_hits,
            footprint_directory_scans,
            memo_hits,
            memo_misses,
        ];
        (counts, attempts)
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
            executions: self.executions.checked_sub(before.executions)?,
            preview_executions: (self.preview_executions).checked_sub(before.preview_executions)?,
            group_key_visits: self.group_key_visits.checked_sub(before.group_key_visits)?,
            component_joins: self.component_joins.checked_sub(before.component_joins)?,
            component_splits: self.component_splits.checked_sub(before.component_splits)?,
            component_visits: self.component_visits.checked_sub(before.component_visits)?,
            early_cutoffs: self.early_cutoffs.checked_sub(before.early_cutoffs)?,
            footprint_skips: self.footprint_skips.checked_sub(before.footprint_skips)?,
            probe_candidates: self.probe_candidates.checked_sub(before.probe_candidates)?,
            probe_hits: self.probe_hits.checked_sub(before.probe_hits)?,
            footprint_directory_scans: self
                .footprint_directory_scans
                .checked_sub(before.footprint_directory_scans)?,
            memo_hits: self.memo_hits.checked_sub(before.memo_hits)?,
            memo_misses: self.memo_misses.checked_sub(before.memo_misses)?,
            attempts: self.attempts.since(before.attempts)?,
            origin: None,
        })
    }
}

fn incomparable(why: &'static str) -> Error {
    Error::unsupported("a difference of two samples", why)
}

pub(crate) type Selection = (&'static str, [u8; 32], CommitId, Option<[u8; 32]>);

/// A sampled callback can finish before its enclosing question or preview
/// is released. Until then a stop, unwind or failed fence discards its work.
pub(crate) struct Completion {
    store: Weak<Mutex<super::MemoStore>>,
    scope: AttemptScope,
    origin: SampleOrigin,
}

impl Completion {
    pub(crate) fn new(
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

    pub(crate) fn release(mut self) {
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
            stats.attempts.of(self.scope).discarded += 1;
        }
    }
}

/// The counters of one open home's memo since they were last reset.
pub(crate) struct Samples {
    book: u64,
    counts: BTreeMap<Selection, ProducerStats>,
}

impl Samples {
    /// Counters no other home, and no earlier book of this one, shares.
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            book: NEXT.fetch_add(1, Ordering::Relaxed),
            counts: BTreeMap::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    pub(crate) fn sample(&mut self, selection: Selection) -> ProducerStats {
        let book = self.book;
        *(self.counts.entry(selection)).or_insert_with(|| ProducerStats {
            origin: Some(SampleOrigin(Origin::Memo(MemoOrigin { book, selection }))),
            ..ProducerStats::default()
        })
    }

    pub(crate) fn get_mut(&mut self, selection: &Selection) -> Option<&mut ProducerStats> {
        self.counts.get_mut(selection)
    }
}

pub use worth_home::ReadingStats;
