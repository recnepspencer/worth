use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;

use worth_query_execution_attempt::facade::ports::AdmittedIdempotencyReadInternalPort as _;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

mod external_settlement;
mod outcome;

use super::WorthQueryApplicationCommitReceipt;

use crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolution;

/// What an idempotency key already means on the current product branch, read
/// through `resolve_admitted_application_idempotency` without committing
/// anything.
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::idempotency_resolution_types::{WorthQueryApplicationIdempotencyResolution, WorthQueryGuardedWorkflowOperationCustody};

#[cfg(test)]
#[path = "idempotency_resolution_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

mod coordination;
