//! Fixed-size page slots behind the frame cache and copy-on-write 4 KiB
//! paged index blocks.

mod checkpoint_view;
mod collection;
mod cow_encode;
mod cow_reclaim;
mod cow_roots;
mod disk_index;
mod index_cache;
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
/// Fixed size of every copy-on-write index block on disk (4 KiB).
pub(crate) const INDEX_BLOCK_BYTES: usize = 4096;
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

/// The page index root a checkpoint publishes as `generation`; zero is before any.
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

/// The copy-on-write 4 KiB index-blocks file for `arena`.
pub(crate) fn blocks_name(arena: u64) -> String {
    format!("pages/blocks-{arena:016x}.dat")
}

/// The external child-references file for `arena`.
pub(crate) fn children_name(arena: u64) -> String {
    format!("pages/children-{arena:016x}.dat")
}

/// Parses `blocks-<16hex>.dat` or `children-<16hex>.dat` (bare filename under `pages/`).
pub(crate) fn parse_arena_file(file: &str) -> Option<u64> {
    let rest = file
        .strip_prefix("blocks-")
        .or_else(|| file.strip_prefix("children-"))?;
    let hex = rest.strip_suffix(".dat")?;
    if hex.len() != 16 {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

/// Reads the arena id from an existing `WRSTPIX3` index root file on media.
pub(crate) fn index_arena(
    media: &dyn crate::Media,
    name: &str,
) -> Result<Option<u64>, crate::Error> {
    let Some(len) = media.stat(name)? else {
        return Ok(None);
    };
    if len < worth_id::usize_to_u64(index_wire::HEADER_BYTES) {
        return Ok(None);
    }
    let raw = media.read_range(name, 0, index_wire::HEADER_BYTES)?;
    Ok(index_wire::peek_arena(&raw))
}
