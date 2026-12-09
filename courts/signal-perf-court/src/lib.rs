//! Instruments for the worth-signal performance court.
//!
//! [`allocations_during`] counts heap allocations through a global
//! allocator the court installs, so each gate measures `worth-signal` from
//! outside without any hook inside the core.

mod allocations;

pub use allocations::{allocations_during, Allocations};
