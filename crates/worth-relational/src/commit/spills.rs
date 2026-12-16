//! Spilled fields at the root-delta boundary. A delta sealed here stored
//! its spilled bytes as it sealed; one built outside a seal stores them
//! through [`keep_spills`], at the cut that admits it. A delta read back
//! from the log names its spilled fields by reference alone, so staging
//! first brings those of relational's own rows into memory.

use std::borrow::Cow;

use worth_store::{BlobId, BlobPin, BlobStore};
use worth_value::BlobRef;

use super::record::RootDelta;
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

impl RootDelta {
    fn lanes(&self) -> [&[LoggedWrite]; 2] {
        match self {
            Self::Commit(commit, _) => [&commit.writes, &commit.home],
            Self::Move { home, .. } | Self::Fork { home, .. } | Self::Delete { home, .. } => {
                [home, &[]]
            }
            Self::Home { writes, .. } => [writes, &[]],
            Self::Incarnation { .. } => [&[], &[]],
        }
    }

    fn lanes_mut(&mut self) -> [&mut [LoggedWrite]; 2] {
        match self {
            Self::Commit(commit, _) => [&mut commit.writes, &mut commit.home],
            Self::Move { home, .. } | Self::Fork { home, .. } | Self::Delete { home, .. } => {
                [home, &mut []]
            }
            Self::Home { writes, .. } => [writes, &mut []],
            Self::Incarnation { .. } => [&mut [], &mut []],
        }
    }

    /// Every row the delta writes, of a branch and of the home.
    pub fn writes(&self) -> impl Iterator<Item = &LoggedWrite> + '_ {
        self.lanes().into_iter().flatten()
    }

    /// The effects the delta sends, each a ledger row once it applies.
    fn effects(&self) -> &[EffectIntent] {
        match self {
            Self::Commit(commit, _) => &commit.effects,
            Self::Move { effects, .. } | Self::Home { effects, .. } => effects,
            Self::Fork { .. } | Self::Delete { .. } | Self::Incarnation { .. } => &[],
        }
    }

    /// Every cell of the delta holding a spilled field whose bytes are
    /// still in memory: its rows', its settled records' and the payloads
    /// of the ledger rows its effects become.
    pub fn unflushed(&self) -> Vec<StoredCell> {
        let settled = match self {
            Self::Commit(commit, _) => Some(commit.derived.settled_cells()),
            Self::Move { .. }
            | Self::Fork { .. }
            | Self::Delete { .. }
            | Self::Home { .. }
            | Self::Incarnation { .. } => None,
        };
        let unflushed = |cell: &StoredCell| cell.unflushed().next().is_some();
        let mut cells: Vec<StoredCell> = (self.writes().filter_map(|write| write.after.as_ref()))
            .chain(settled.into_iter().flatten())
            .filter(|cell| unflushed(cell))
            .cloned()
            .collect();
        let payloads = self.effects().iter().map(|effect| effect.payload.stored());
        cells.extend(payloads.filter(unflushed));
        cells
    }

    /// Every blob the delta's settled records keep alive.
    pub fn settled_blobs(&self) -> impl Iterator<Item = &BlobRef> + '_ {
        let settled = match self {
            Self::Commit(commit, _) => Some(commit.derived.held_blobs()),
            Self::Move { .. }
            | Self::Fork { .. }
            | Self::Delete { .. }
            | Self::Home { .. }
            | Self::Incarnation { .. } => None,
        };
        settled.into_iter().flatten()
    }

    /// The delta as staging reads it: every write to a row of relational's
    /// own with its spilled fields in memory, read through `pages`.
    pub(super) fn warmed(&self, pages: &Pages) -> Result<Cow<'_, Self>, Error> {
        if !self.writes().any(LoggedWrite::cold) {
            return Ok(Cow::Borrowed(self));
        }
        let mut warm = self.clone();
        for write in warm.lanes_mut().into_iter().flatten() {
            write.warm(pages)?;
        }
        Ok(Cow::Owned(warm))
    }
}
