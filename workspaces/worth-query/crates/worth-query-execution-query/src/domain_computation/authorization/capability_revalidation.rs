//! Current capability re-admission at privileged transitions.

use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod active_currentness;
use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::denial as denial_mod;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use denial_mod::{denial, inconsistent_refresh};
use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::WorthQueryCapabilityRefresh;
mod installed_basis;
mod prepared_read;

use worth_query_installation::facade::ApplicationSchema;

use super::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use super::WorthQueryRetainedCapabilityAuthorization;

use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

pub use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::observation;
pub use observation::WorthQueryCapabilityRevalidationObservation;

enum WorthQueryCapabilityRefreshTime<'sample> {
    Fresh,
    ReuseWhenTimelineMatches(&'sample super::WorthQueryRuntimeTimeSample),
}

mod coordination;
