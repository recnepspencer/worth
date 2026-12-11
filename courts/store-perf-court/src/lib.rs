//! Instruments for the worth-store performance court.
//!
//! [`allocations_during`] counts heap allocations through a global
//! allocator the court installs, and [`TalliedMedia`] counts media
//! operations by artifact class, so each gate measures `worth-store` from
//! outside without any hook inside the core.

mod allocations;
mod tallied_media;

pub use allocations::{allocations_during, peak_bytes_during};
pub use tallied_media::{MediaTally, TalliedMedia};
