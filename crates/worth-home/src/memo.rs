//! Durable memo admission and causal inspection.
use super::{Error, Home, Receipt};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{admit, cell, LoggedWrite, MemoPutOp, RootDelta, RowKey, SystemCluster};
use worth_value::Value;

fn memo_key(key: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Memo, key, aspect)
}

impl Home {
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
/// first, so memory never holds more than `max_entries` outputs. Durable
/// rows past theirs are retired by storage maintenance, the oldest saved
/// first
/// by the storage operator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoBudget {
    max_entries: NonZeroUsize,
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
            max_resident_bytes: 32 << 20,
            max_durable_rows: DEFAULT_DURABLE_ROWS,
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
    /// Readings charged to the budget but not resident: those awaiting their
    /// release, and those a released preview keeps for its landing.
    pub staged: usize,
    pub read_units: usize,
    /// Encoded payload bytes charged to staged and resident answers.
    pub answer_bytes: usize,
    pub held_outside: usize,
}
