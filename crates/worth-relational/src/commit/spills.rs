//! Spilled fields at the root-delta boundary. A delta sealed here stored
//! its spilled bytes as it sealed; one built outside a seal stores them
//! through [`keep_spills`], at the cut that admits it. A delta read back
//! from the log names its spilled fields by reference alone, so staging
//! first brings those of relational's own rows into memory.

use std::borrow::Cow;

use worth_store::{BlobId, BlobPin, BlobStore};
use worth_value::BlobRef;

use super::record::{RefOp, RootDelta};
use super::seal::store_blob;
use crate::effects::EffectIntent;
use crate::pages::Pages;
use crate::rows::{LoggedWrite, SpillRef, StoredCell};
use crate::Error;

/// Holds the bytes of `spill` in `store` until publication, storing them
/// unless the store already holds them.
pub(super) fn keep(
    store: &BlobStore,
    (spill, bytes): (&SpillRef, &[u8]),
    pins: &mut Vec<BlobPin>,
) -> Result<(), Error> {
    let blob = spill.blob();
    if let Ok(reader) = store.reader(BlobId::from_bytes(blob.chunk_root()))
        && reader.len() == blob.length()
    {
        pins.push(reader.into_pin());
        return Ok(());
    }
    if store_blob(store, bytes, pins)? != *blob {
        return Err(Error::Corrupt("a spilled field differs from its reference"));
    }
    Ok(())
}

/// Stores every spilled field of `cells` whose bytes are still in memory,
/// each pinned until the caller publishes the record naming it.
pub fn keep_spills(store: &BlobStore, cells: &[StoredCell]) -> Result<Vec<BlobPin>, Error> {
    let mut pins = Vec::new();
    for unflushed in cells.iter().flat_map(StoredCell::unflushed) {
        keep(store, unflushed, &mut pins)?;
    }
    Ok(pins)
}

/// Only memo rows support cold output fields among home writes. Retain
/// their inline metadata for causal postings and admission checks.
pub(super) fn release_memos(writes: &mut [LoggedWrite]) {
    for write in writes {
        if write.key.cluster() == crate::rows::SystemCluster::Memo.id()
            && let Some(cold) = write.after.as_ref().and_then(StoredCell::released)
        {
            write.after = Some(cold);
        }
    }
}

impl RootDelta {
    pub fn writes(&self) -> impl Iterator<Item = &LoggedWrite> + '_ {
        let branch = self
            .commit()
            .into_iter()
            .flat_map(|c| c.writes.iter().chain(&c.home));
        let extra = match self {
            Self::Transaction { writes, .. } => writes.as_slice(),
            Self::Incarnation { .. } => &[],
        };
        branch.chain(extra)
    }

    pub fn effects(&self) -> impl Iterator<Item = &EffectIntent> + '_ {
        let extra = match self {
            Self::Transaction { effects, .. } => effects.as_slice(),
            Self::Incarnation { .. } => &[],
        };
        self.commit()
            .into_iter()
            .flat_map(|c| &c.effects)
            .chain(extra)
    }

    /// Every cell of the delta holding a spilled field whose bytes are
    /// still in memory: its rows', its settled records' and the payloads
    /// of the ledger rows its effects become.
    pub fn unflushed(&self) -> Vec<StoredCell> {
        let settled = self.commit().map(|commit| commit.derived.settled_cells());
        let unflushed = |cell: &StoredCell| cell.unflushed().next().is_some();
        let mut cells: Vec<StoredCell> = (self.writes().filter_map(|write| write.after.as_ref()))
            .chain(settled.into_iter().flatten())
            .filter(|cell| unflushed(cell))
            .cloned()
            .collect();
        let payloads = self.effects().map(|effect| effect.payload.stored());
        cells.extend(payloads.filter(unflushed));
        cells
    }

    /// Every blob the delta's logged derived replacements name — only
    /// `after` cells of an explicit derived delta travel on the WAL wire.
    pub fn settled_blobs(&self) -> impl Iterator<Item = &BlobRef> + '_ {
        let settled = self
            .commit()
            .filter(|commit| commit.derived.explicit())
            .map(|commit| commit.derived.settled_cells());
        settled
            .into_iter()
            .flatten()
            .flat_map(StoredCell::held_blobs)
    }

    /// The delta as staging reads it: every write to a row of relational's
    /// own with its spilled fields in memory, read through `pages`.
    pub(super) fn warmed(&self, pages: &Pages) -> Result<Cow<'_, Self>, Error> {
        if !self.writes().any(LoggedWrite::cold) {
            return Ok(Cow::Borrowed(self));
        }
        let mut warm = self.clone();
        if let Self::Transaction { ops, writes, .. } = &mut warm {
            for op in ops {
                if let RefOp::PublishCommit(c) = op {
                    let c = &mut **c;
                    for write in c.writes.iter_mut().chain(&mut c.home) {
                        write.warm(pages)?;
                    }
                }
            }
            for write in writes {
                write.warm(pages)?;
            }
        }
        Ok(Cow::Owned(warm))
    }
}
