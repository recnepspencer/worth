//! Fixed-size page slots behind the frame cache.

mod collection;
mod node_store;
mod pins;
mod table;

pub use node_store::PagedNodeStore;
pub use pins::{PinnedFrame, RootPin};

pub(crate) use table::PageTable;

/// The bytes one page slot occupies on the media.
pub(crate) const PAGE_SLOT_BYTES: usize = 4096;
/// The header in front of every page: generation, length and CRC32C.
pub(crate) const PAGE_HEADER_BYTES: usize = 16;
/// The largest page payload.
pub const MAX_PAGE_BYTES: usize = PAGE_SLOT_BYTES - PAGE_HEADER_BYTES;
pub(crate) const SLOTS_NAME: &str = "pages/slots.dat";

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
        let (slot, generation) = bytes.split_at(8);
        Self {
            slot: u64::from_le_bytes(slot.try_into().expect("eight bytes")),
            generation: u64::from_le_bytes(generation.try_into().expect("eight bytes")),
        }
    }
}

pub(crate) fn index_name(generation: u64) -> String {
    format!("pages/index-{generation:016x}")
}
