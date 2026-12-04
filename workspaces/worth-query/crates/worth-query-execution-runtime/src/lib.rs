#![cfg_attr(
    not(test),
    deny(clippy::iter_over_hash_type, clippy::disallowed_methods)
)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Installed Query execution runtime substrate: product world, provider
//! sessions, managed runs, convergence epochs, artifacts, bindings,
//! advancement phases, and obligation history.

#![forbid(unsafe_code)]
#![recursion_limit = "256"]

mod advancement_phase_internal_port;
mod basis;
mod domain_computation;
mod managed_run_custody_port;
mod ports;
mod product_world_internal_port;

pub(crate) use worth_query_execution_foundation::facade::{
    equality_type_id, execution_digest, relational_snapshot_release,
};

mod authorization_denial;

mod retained_decision_fact_denial;

mod application_attempt_denial;

mod idempotency_resolution_denial;

mod recovery_handle_denial;

mod operation_input_capture_denial;

mod storage_retention_denial;

mod inbound_source_control_denial;

mod application_continuation_denial;

mod product_recovery_release_denial;

pub mod facade;

#[cfg(test)]
mod denial_report_tests;
