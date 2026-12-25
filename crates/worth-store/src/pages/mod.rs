//! Fixed-size page slots behind the frame cache.

mod checkpoint_view;
mod collection;
mod disk_index;
mod index_cache;
mod index_encode;
mod index_wire;
mod node_store;
mod pins;
mod readers;
mod table;
mod write_back;

pub use node_store::PagedNodeStore;
pub use pins::{PinnedFrame, RootPin};

pub(crate) use readers::SnapshotReaders;
pub(crate) use table::PageTable;

pub(crate) use crate::cache::PAGE_SLOT_BYTES;
/// The header in front of every page: generation, length and CRC32C.
const PAGE_HEADER_BYTES: usize = 16;
/// The largest page payload.
pub const MAX_PAGE_BYTES: usize = PAGE_SLOT_BYTES - PAGE_HEADER_BYTES;
/// The most child references one page may carry.
pub const MAX_PAGE_CHILDREN: usize = 16_384;
const SLOTS_NAME: &str = "pages/slots.dat";
/// What a home no checkpoint has published to has for an index: an empty
/// file, for its snapshots to share.
const EMPTY_INDEX: &str = "pages/empty-index";

/// One page: its slot and the generation the slot was allocated at.
///
/// A reference is plain data an upper layer may encode inside its own pages
/// (`to_bytes` / `from_bytes`). It confers nothing: every read checks it
/// against the page table, so a reference to a reclaimed and reused slot is
/// refused with [`crate::Error::StaleGeneration`] instead of reading another
/// page's bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PageRef {
    slot: u64,
    generation: u64,
}

impl PageRef {
    pub(crate) const fn new(slot: u64, generation: u64) -> Self {
        Self { slot, generation }
    }

    pub const fn slot(self) -> u64 {
        self.slot
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }

    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&self.slot.to_le_bytes());
        bytes[8..].copy_from_slice(&self.generation.to_le_bytes());
        bytes
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        let [s0, s1, s2, s3, s4, s5, s6, s7, g0, g1, g2, g3, g4, g5, g6, g7] = bytes;
        Self {
            slot: u64::from_le_bytes([s0, s1, s2, s3, s4, s5, s6, s7]),
            generation: u64::from_le_bytes([g0, g1, g2, g3, g4, g5, g6, g7]),
        }
    }
}

/// The page index a checkpoint publishes as `generation`; zero is before any.
pub(crate) fn index_name(generation: u64) -> String {
    match generation {
        0 => EMPTY_INDEX.to_owned(),
        _ => format!("pages/index-{generation:016x}"),
    }
}

/// The generation [`index_name`] names; `None` for any other artifact.
pub(crate) fn index_generation(name: &str) -> Option<u64> {
    if name == EMPTY_INDEX {
        return Some(0);
    }
    let digits = name.strip_prefix("pages/index-")?;
    let generation = u64::from_str_radix(digits, 16).ok()?;
    (index_name(generation) == name).then_some(generation)
}
