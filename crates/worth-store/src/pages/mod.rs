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
