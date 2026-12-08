//! Admission fencing and draining for serving shutdown.

mod contract;
mod fence;
#[cfg(test)]
mod ordered_journal_tests;
#[cfg(test)]
pub(super) mod serving_tests;
#[cfg(test)]
mod tests;

pub(super) use super::shutdown_coordinator::ShutdownCoordinator;
pub use super::shutdown_coordinator::{AbortedRuntime, ClosedRuntime};
pub use contract::{ShutdownFailure, ShutdownFenceDenial, ShutdownFlushPolicy, ShutdownReport};
pub(super) use fence::{InFlightOpGuard, OwnedInFlightOpGuard, ShutdownFence};
