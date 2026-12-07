//! Compiler-total lifecycle dispatch for one application's Home participants.

mod participant;
mod registry;
#[cfg(test)]
mod tests;

pub use participant::{HomeCustodyParticipant, ALL_PARTICIPANTS};
pub use registry::{
    HomeLifecycleEvent, HomeLifecycleFailure, HomeLifecycleHooks, HomeLifecycleRegistry,
    HomeShutdownReport,
};
