//! Optional cache pages; authoritative Signal source is stored separately.
mod basis;
mod header_match;
mod key;
mod page;
mod page_lookup;
mod row_extent;

pub use basis::SignalOverlayBasis;
pub use key::{
    DisclosureScopeKey, InputDependencyDigest, OverlayEntryKey, OverlayInputDependency,
    SchemaVersionDigest,
};
pub use page::{
    EncodedSignalOverlayPage, SignalOverlayPage, SignalOverlayPageDenial,
    SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
};
