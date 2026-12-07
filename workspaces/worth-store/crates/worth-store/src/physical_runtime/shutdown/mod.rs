//! Admission fencing and draining for serving shutdown.

mod contract;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "S4-B2 connects the fence to serving")
)]
mod fence;
#[cfg(test)]
mod tests;

pub(super) use super::shutdown_coordinator::ShutdownCoordinator;
pub use super::shutdown_coordinator::{AbortedRuntime, ClosedRuntime};
pub use contract::{ShutdownFenceDenial, ShutdownFlushPolicy, ShutdownReport};
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "S4-B2 connects the fence to serving")
)]
pub(super) use fence::ShutdownFence;
