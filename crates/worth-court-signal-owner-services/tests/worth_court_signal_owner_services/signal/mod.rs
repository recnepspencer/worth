//! Fast integration courts.
mod authored_frame_refusal;
mod authored_image;
mod authored_readmission;
mod bulk_read_currentness;
mod durable_artifacts;
mod runtime_read_settlement;
#[allow(unused_imports)]
use crate::branch_bases_example;

/// The documented owner workflow runs whole, exactly as the example binary.
#[test]
fn branch_bases_owner_workflow_runs_as_documented() {
    crate::branch_bases_example::main();
}
#[path = "branch_basis_contract/mod.rs"]
pub(crate) mod branch_basis_contract;
#[path = "branch_operation_contract/mod.rs"]
pub(crate) mod branch_operation_contract;
#[path = "branch_retention_lifecycle/mod.rs"]
pub(crate) mod branch_retention_lifecycle;
#[path = "request_differential/mod.rs"]
pub(crate) mod request_differential;
#[path = "signal_owner_services/mod.rs"]
pub(crate) mod signal_owner_services;

pub(crate) mod observed;
mod volatile_input;
