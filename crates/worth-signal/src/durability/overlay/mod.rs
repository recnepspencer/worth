//! Optional cache pages; authoritative Signal source is stored separately.
mod basis;
mod header_match;
mod key;
mod page;
mod page_lookup;
mod reading_overlay;
mod reading_topology;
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
pub use reading_overlay::{SignalReadingInputs, SignalReadingOverlay};
pub use reading_topology::{InstalledSignalReading, SignalReadingTopology};
