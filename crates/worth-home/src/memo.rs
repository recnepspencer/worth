//! Durable memo admission and causal inspection.
use super::{Error, Home, Receipt};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{admit, cell, LoggedWrite, MemoPutOp, RootDelta, RowKey, SystemCluster};
use worth_value::Value;

fn memo_key(key: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Memo, key, aspect)
}

impl Home {
    /// Judge expiry at the end of the walk using this home's recovered
    /// monotone clock, including on a hit of the checked prefix.
    pub fn answer_standing<E: From<Error>>(
        &self,
        view: &worth_relational::ReadView,
        line: &mut worth_relational::AnswerLine,
        work: &worth_exec::Work,
        unchanged: impl FnMut(
            &worth_relational::RecordedReads,
            &worth_relational::ReadView,
            worth_relational::ReadView,
        ) -> Result<bool, E>,
    ) -> Result<worth_relational::StandingVerdict, E> {
        view.answer_standing(self.home_id(), line, work, || self.now(), unchanged)
    }

    /// Inspect memo headers and dependency metadata without reading results.
    pub fn visit_memos<E: From<Error>>(
        &self,
        audience: (BranchId, [u8; 32]),
        query: worth_relational::MemoQuery,
        select: impl Fn(&worth_relational::StoredCell) -> Option<CommitId>,
        visit: impl FnMut(
            (EntityId, usize),
            CommitId,
            &[Value],
        )
            -> Result<Option<std::collections::BTreeSet<worth_relational::MemoInput>>, E>,
    ) -> Result<usize, E> {
        self.root()?.home_rows.visit_memos(
            self.store().is_snapshot(),
            audience,
            query,
            select,
            visit,
        )
    }

    /// Writes a tier-two memo row. It reads nothing, so it never conflicts
    /// with — and never overwrites — a concurrent grant change.
    pub fn memo_put(
        &self,
        key: EntityId,
        aspect: SchemaAspectId,
        fields: Option<Vec<Value>>,
    ) -> Result<Receipt, Error> {
        self.memo_put_batch(aspect, &[(key, fields)])
    }
    /// One root delta for a released reading and its demanded readings.
    pub fn memo_put_batch(
        &self,
        aspect: SchemaAspectId,
        rows: &[(EntityId, Option<Vec<Value>>)],
    ) -> Result<Receipt, Error> {
        let pass = admit::<MemoPutOp>(&self.shared.admission)?;
        self.moved(&pass, &[], |_, _| {
            let writes = rows
                .iter()
                .map(|(key, fields)| {
                    LoggedWrite::authored(memo_key(*key, aspect), fields.clone().map(cell))
                })
                .collect();
            Ok(RootDelta::transaction(Vec::new(), writes))
        })
    }
    /// The tier-two memo row at `key`. One retired since this root was
    /// shown may have lost its spilled output, and the writer of a
    /// snapshot's directory may move or unlink any: that is a miss.
    /// Check inline metadata on this same root before fetching any spilled field.
    pub fn memo(
        &self,
        key: EntityId,
        aspect: SchemaAspectId,
        accepts: impl FnOnce(&worth_relational::StoredCell) -> bool,
    ) -> Result<Option<Vec<Value>>, Error> {
        let root = self.root()?;
        let Some(row) = root.home_rows.get(&memo_key(key, aspect))? else {
            return Ok(None);
        };
        if !accepts(row.cell()) {
            return Ok(None);
        }
        match row.cell().materialize(root.home_rows.pages()) {
            Ok(fields) => Ok(Some(fields.to_vec())),
            Err(Error::Store(worth_store::Error::BlobMissing { .. })) => Ok(None),
            Err(Error::Store(_)) if self.store().is_snapshot() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

use std::num::NonZeroUsize;
/// How many memoized outputs one home keeps, resident and durable. A
/// recording past the resident budget evicts the entry used least recently
/// first. Storage maintenance retires excess durable rows oldest first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoBudget {
    max_entries: NonZeroUsize,
    max_resident_units: usize,
    max_reading_units: usize,
    pub(crate) graph_branches: NonZeroUsize,
    pub(crate) graph_positions: NonZeroUsize,
    producer_depth: usize,
    diff_page_size: NonZeroUsize,
    max_previews: usize,
    pub(crate) max_rehearsals: usize,
    max_resident_bytes: usize,
    max_durable_rows: u64,
}

const DEFAULT_ENTRIES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(4095);
const DEFAULT_DURABLE_ROWS: u64 = 1 << 16;

impl MemoBudget {
    /// At most `max_entries` resident outputs, and 65,536 durable rows.
    pub const fn entries(max_entries: NonZeroUsize) -> Self {
        Self {
            max_entries,
            max_resident_units: 1 << 19,
            max_reading_units: worth_relational::MAX_READING_UNITS,
            graph_branches: NonZeroUsize::MIN.saturating_add(255),
            graph_positions: NonZeroUsize::MIN.saturating_add(4095),
            producer_depth: Self::MAX_PRODUCER_DEPTH,
            diff_page_size: NonZeroUsize::MIN.saturating_add(4095),
            max_previews: 8,
            max_rehearsals: 16,
            max_resident_bytes: 32 << 20,
            max_durable_rows: DEFAULT_DURABLE_ROWS,
        }
    }

    /// Aggregate units shared by recordings, staged answers and residents.
    pub const fn resident_units(self, max_resident_units: usize) -> Self {
        Self {
            max_resident_units,
            ..self
        }
    }

    pub const fn max_resident_units(self) -> usize {
        self.max_resident_units
    }

    /// Refuse an admission threshold beyond the durable representation.
    pub const fn reading_units(self, max_reading_units: usize) -> Option<Self> {
        if max_reading_units > worth_relational::MAX_READING_UNITS {
            return None;
        }
        Some(Self {
            max_reading_units,
            ..self
        })
    }

    pub const fn max_reading_units(self) -> usize {
        self.max_reading_units
    }

    /// Branch graphs per home and recent published positions per graph.
    pub const fn graph_retention(self, branches: NonZeroUsize, positions: NonZeroUsize) -> Self {
        Self {
            graph_branches: branches,
            graph_positions: positions,
            ..self
        }
    }

    /// Native producer callbacks recurse on the worker stack.
    pub const MAX_PRODUCER_DEPTH: usize = 16;

    /// Maximum simultaneous producer calls, including the root.
    pub const fn producer_depth(self, depth: NonZeroUsize) -> Option<Self> {
        if depth.get() > Self::MAX_PRODUCER_DEPTH {
            return None;
        }
        Some(Self {
            producer_depth: depth.get(),
            ..self
        })
    }

    pub const fn max_producer_depth(self) -> usize {
        self.producer_depth
    }

    /// Rows buffered per comparison page. All pages are checked.
    pub const fn diff_page(self, diff_page_size: NonZeroUsize) -> Self {
        Self {
            diff_page_size,
            ..self
        }
    }

    pub const fn diff_page_size(self) -> NonZeroUsize {
        self.diff_page_size
    }

    /// Released preview roots kept for reuse. Zero disables retention.
    pub const fn previews(self, max_previews: usize) -> Self {
        Self {
            max_previews,
            ..self
        }
    }

    pub const fn max_previews(self) -> usize {
        self.max_previews
    }

    /// Principals whose latest merge settlement is kept. Zero disables reuse.
    pub const fn merge_rehearsals(self, max_rehearsals: usize) -> Self {
        Self {
            max_rehearsals,
            ..self
        }
    }

    /// Cap the encoded payloads of resident and staged answers (default 32 MiB).
    pub const fn resident_bytes(self, max_resident_bytes: usize) -> Self {
        Self {
            max_resident_bytes,
            ..self
        }
    }

    pub const fn max_resident_bytes(self) -> usize {
        self.max_resident_bytes
    }

    /// This budget, retaining at most `max_durable_rows` durable rows.
    pub const fn durable_rows(self, max_durable_rows: u64) -> Self {
        Self {
            max_durable_rows,
            ..self
        }
    }

    pub const fn max_durable_rows(self) -> u64 {
        self.max_durable_rows
    }

    pub const fn max_entries(self) -> NonZeroUsize {
        self.max_entries
    }
}

impl Default for MemoBudget {
    /// 4096 resident outputs and 65,536 durable rows.
    fn default() -> Self {
        Self::entries(DEFAULT_ENTRIES)
    }
}

/// Operator observations of raw invalidation and admission work.
/// These counts can include changes hidden from individual readers.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReadingStats {
    pub marked: u64,
    pub compared: u64,
    /// Row diffs built for unpublished reading validation.
    pub preview_diffs: u64,
    /// Durable slot lookups, including checks before writing a replacement.
    pub durable_lookups: u64,
    /// Durable rows visited through causal postings.
    pub causal_memos: u64,
    pub admitted: u64,
    pub not_admitted: u64,
    pub nodes: usize,
    /// Charged to the budget but not resident: readings awaiting their
    /// release, those a released preview keeps for its landing, and how far
    /// each stored answer was checked.
    pub staged: usize,
    pub read_units: usize,
    /// Encoded payload bytes charged to staged and resident answers.
    pub answer_bytes: usize,
    pub held_outside: usize,
}
