#![cfg_attr(
    not(test),
    deny(clippy::iter_over_hash_type, clippy::disallowed_methods)
)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Installed Query execution authority.
//!
//! Admission decides resource eligibility. This package consumes that proof,
//! mints attempt-local provider sessions, and carries execution evidence.

#![forbid(unsafe_code)]
// Auto-trait walks through retained Relational trees exceed the default
// depth in both ownership courts and rustdoc.
#![recursion_limit = "256"]

mod basis {
    pub use worth_query_execution_runtime::facade::basis::{
        WorthQueryExpectedProductBasisDescription, WorthQueryProductBranch,
        WorthQueryProductBranchAdmissionDenial, WorthQueryProductBranchAdmissionRefusalKind,
        WorthQueryProductBranchCreateError, WorthQueryProductBranchCreationContinuation,
        WorthQueryProductBranchCreationRecovery, WorthQueryProductBranchCreationRecoveryCause,
        WorthQueryProductBranchCreationRecoveryFailure,
        WorthQueryProductBranchCreationRecoveryInspection,
        WorthQueryProductBranchCreationRecoveryNextAction,
        WorthQueryProductBranchCreationRecoveryRelease,
        WorthQueryProductBranchCreationRecoveryReleaseFailure, WorthQueryProductBranchFork,
        WorthQueryProductBranchLease, WorthQueryProductBranchOwnerCleanupWork,
        WorthQueryProductBranchReadIdentity, WorthQueryProductBranchReadPosition,
        WorthQueryProductBranchRecoveryDenial, WorthQueryProductBranches,
        WorthQueryProductObservationLease, WorthQuerySourceProgramResolver,
        WorthQueryWorkspaceGestureFork,
    };

    #[cfg(test)]
    #[path = "mod_inline_type_budget.rs"]
    pub(crate) mod inline_type_budget;
}
mod domain_computation;
pub(crate) use worth_query_execution_foundation::facade::{
    equality_type_id, execution_digest, relational_snapshot_release,
};

pub mod facade;
pub mod publication_boundary;

#[doc(hidden)]
#[path = "court_doors_for_test/mod.rs"]
pub mod court_doors_for_test;
#[cfg(test)]
#[path = "lib_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
#[cfg(test)]
mod inline_type_sizes;
pub use worth_query_execution_lineage::facade::test_read_stops;

#[cfg(doctest)]
pub mod doctest_boundaries;
