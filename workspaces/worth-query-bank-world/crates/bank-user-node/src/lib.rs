#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Independently authenticated user-node process boundary.

#![forbid(unsafe_code)]

mod configuration;
mod process;
mod protocol;
mod server;
mod session;

#[path = "cold_certification.rs"]
pub(crate) mod cold_certification_for_test;

pub use process::run as run_bank_user_node_process;
pub use protocol::{
    BankUserNodeAccountActivityPageOutcome, BankUserNodeAccountSummaryOutcome,
    BankUserNodeAuthorizationOutcome, BankUserNodeDenial, BankUserNodeDenialKind,
    BankUserNodeElevationApprovalOutcome, BankUserNodeElevationRequestOutcome,
    BankUserNodeElevationRevocationOutcome, BankUserNodeEstateNotificationOutcome,
    BankUserNodeMandatoryReviewOutcome, BankUserNodeMutationOutcome,
    BankUserNodeRecoveryInspectionOutcome, BankUserNodeRecoverySafeRetryOutcome,
};
