pub mod decision_query;
pub use decision_query::native_decision_cause;

use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use crate::domain_computation::primary_graph::WorthQueryOperationProjectionDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

/// Refusal to run a mutation handler for an admitted operation.
#[derive(Debug)]
pub enum MutationHandlerExecutionDenial {
    DurableBindingAdmission(
        worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenial,
    ),
    DurableStateAdmission(
        crate::domain_computation::execution_runtime::product_world::WorthQueryDurableStateAdmissionDenial,
    ),
    ForeignAdvancementPhase(
        crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase,
    ),
    Projection(WorthQueryOperationProjectionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
    Handler(HandlerExecutionDenial),
    WorkflowControl,
    InputNotAdmitted,
    HandlerNotInstalled,
}

worth_query_admission::query_denial_report!(
    MutationHandlerExecutionDenial, "query.mutation_handler", "The mutation handler could not execute.",
    match {
        Self::DurableStateAdmission(cause) => (from cause),
        Self::DurableBindingAdmission(cause) => (Defect; cause),
        Self::Attempt(cause) => (from cause),
        Self::ForeignAdvancementPhase(_) | Self::WorkflowControl => (Authorization),
        Self::Projection(_) | Self::Handler(_) => (Invariant),
        Self::InputNotAdmitted => (InvalidInput),
        Self::HandlerNotInstalled => (Defect),
    }
);
