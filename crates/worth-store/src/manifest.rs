//! The `WRSTMAN1` manifest: the one durable root of a store.
//!
//! The manifest is only ever published by `atomic_replace`, so after any
//! crash it is either the previous version or the next one. It records the
//! reserved recovery epoch and the recovery cut, the last checkpoint (its
//! LSN, generation, page index and roots), and the first WAL segment that
//! checkpoint still needs.

use worth_id::{HomeId, Stamp};

use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, PageRef};

pub(crate) const MANIFEST_NAME: &str = "manifest";
const MAGIC: &[u8; 8] = b"WRSTMAN1";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Manifest {
    pub(crate) home: HomeId,
    /// The recovery epoch reserved by the last open; commits carry it.
    pub(crate) epoch: u32,
    /// The last valid LSN found by the recovery that reserved `epoch`.
    pub(crate) recovery_cut: u64,
    pub(crate) checkpoint_lsn: u64,
    pub(crate) checkpoint_generation: u64,
    pub(crate) wal_first_segment: u64,
    /// The generation of the page index file; zero when no page was checkpointed.
    pub(crate) page_index: u64,
    pub(crate) roots: Vec<PageRef>,
}

impl Manifest {
    pub(crate) fn fresh(home: HomeId) -> Self {
        Self {
            home,
            epoch: 0,
            recovery_cut: 0,
            checkpoint_lsn: 0,
            checkpoint_generation: 0,
            wal_first_segment: 1,
            page_index: 0,
            roots: Vec::new(),
        }
    }

    /// A fresh manifest whose log resumes strictly above `floor`: its
    /// checkpoint covers the floor's LSN and its next recovery reserves an
    /// epoch past the floor's, so no `(epoch, LSN)` stamp, nor any id
    /// derived from an LSN, repeats one issued at or below the floor.
    pub(crate) fn above(home: HomeId, floor: Stamp) -> Self {
        let lsn = floor.seq().get();
        Self {
            epoch: floor.epoch().get(),
            recovery_cut: lsn,
            checkpoint_lsn: lsn,
            ..Self::fresh(home)
        }
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut writer = LeWriter::with_capacity(80 + 16 * self.roots.len());
        writer
            .bytes(MAGIC)
            .bytes(&self.home.to_bytes())
            .u32(self.epoch)
            .u64(self.recovery_cut)
            .u64(self.checkpoint_lsn)
            .u64(self.checkpoint_generation)
            .u64(self.wal_first_segment)
            .u64(self.page_index)
            .count(self.roots.len())?;
        for root in &self.roots {
            writer.bytes(&root.to_bytes());
        }
        Ok(writer.finish_with_crc())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut reader = LeReader::checked(MANIFEST_NAME, bytes)?;
        reader.expect(MAGIC, "not a WRSTMAN1 manifest")?;
        let home = HomeId::from_bytes(reader.array()?);
        let epoch = reader.u32()?;
        let recovery_cut = reader.u64()?;
        let checkpoint_lsn = reader.u64()?;
        let checkpoint_generation = reader.u64()?;
        let wal_first_segment = reader.u64()?;
        let page_index = reader.u64()?;
        let count = reader.count(16)?;
        let mut roots = Vec::with_capacity(count);
        for _ in 0..count {
            roots.push(PageRef::from_bytes(reader.array()?));
        }
        reader.end()?;
        Ok(Self {
            home,
            epoch,
            recovery_cut,
            checkpoint_lsn,
            checkpoint_generation,
            wal_first_segment,
            page_index,
            roots,
        })
    }
}
