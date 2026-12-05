//! Installed readmission and binding custody for all governance commits.
#![deny(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use super::*;

/// Installed entry follows proof of program membership in the composition root.
/// Direct entry checks the operation's publication posture in this runtime.
#[derive(Clone, Copy)]
pub enum GovernanceCommitEntrance {
    Direct,
    Installed,
}

mod coordination;
