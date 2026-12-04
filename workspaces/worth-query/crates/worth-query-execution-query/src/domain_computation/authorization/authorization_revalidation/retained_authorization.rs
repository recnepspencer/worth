//! Exact readmission of retained conventional and capability authorization.

use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;

use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;

mod coordination;
