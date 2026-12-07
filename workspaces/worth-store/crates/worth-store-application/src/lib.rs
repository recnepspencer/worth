//! One Store-owned application lifecycle, composed by the Query host.
//!
//! Opening progresses through concrete recovery custody. A partial native
//! readmission is not application service and grants no absent owner proof.

mod checkpoint;
mod close;
mod deadline;
mod descriptor;
mod discard;
mod frame_encoding;
mod global_reachability;
mod global_relational;
mod historical_cursor;
mod home_branch_custody;
mod home_context;
#[cfg(feature = "certification-test-authority")]
mod home_controls_for_test;
mod home_forks;
mod home_request;
mod home_retention;
pub mod lifecycle_registry;
mod memory_blobs;
mod open;
mod opening_control;
mod query_corrections;
mod query_dispatch;
mod query_journal;
mod query_obligations;
mod registry;
mod relational_preparation;
mod request_stage;
mod resolve;
mod signal_medium;
mod storage;
#[cfg(test)]
mod tests;
mod world_section;

pub mod facade;
pub use facade::*;
