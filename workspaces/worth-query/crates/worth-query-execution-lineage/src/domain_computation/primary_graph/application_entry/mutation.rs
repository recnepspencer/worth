pub use super::super::handler::HandlerInterruption;
pub mod decision_plan;
pub mod durable_capability;
pub use decision_plan::WorthQueryDecisionPlan;
pub use durable_capability::WorthQueryOperationDurableCapability;
pub mod home_retirement;
pub use home_retirement::{
    WorthQueryOperationHomeRetirementDenial, WorthQueryOperationHomeRetirementProgress,
};
pub mod execution;
pub mod execution_report;
mod keyed_entity;
pub use execution::MutationHandlerExecutionDenial;
pub use execution_report::{
    WorthQueryMutationHandlerExecutionReport, WorthQueryMutationHandlerProjectionWork,
    WorthQueryMutationHandlerWork,
};

impl HandlerExecutionDenial {
    /// The exact Native stop retained by ordinary or managed-index decision preparation.
    pub fn native_decision_refusal(
        &self,
    ) -> Option<&worth_relational::facade::mvcc::CompanionPreflightStop> {
        let source = std::error::Error::source(self)?;
        execution::native_decision_cause(source).or_else(|| {
            crate::domain_computation::primary_graph::invariant_projection::native_index_decision_cause(source)
        })
    }
}

impl From<worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>
    for HandlerExecutionDenial
{
    fn from(
        source: worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial,
    ) -> Self {
        Self::new(source)
    }
}

impl From<worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial>
    for HandlerExecutionDenial
{
    fn from(
        source: worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    ) -> Self {
        Self::new(source)
    }
}

#[cfg(test)]
mod handler_denial_conversion_tests {
    use super::*;
    use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
    use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
    use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenialKind;
    use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

    #[test]
    fn attempt_and_traversal_denials_convert_into_handler_execution_denial() {
        let attempt = WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
            "field-write",
        );
        let execution: HandlerExecutionDenial = attempt.into();
        let recovered = execution
            .downcast::<WorthQueryApplicationAttemptDenial>()
            .expect("original attempt denial stays recoverable");
        assert_eq!(
            recovered.kind(),
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect
        );
        assert_eq!(recovered.subject(), "field-write");

        let traversal = WorthQueryInvariantProjectionTraversalDenial::new(
            WorthQueryInvariantProjectionTraversalDenialKind::RelationNotInstalled,
            "links",
        );
        let result: HandlerResult<u32, ()> = Err(traversal).into();
        let HandlerResult::ExecutionDenied(execution) = result else {
            panic!("traversal error converts into ExecutionDenied");
        };
        let recovered = execution
            .downcast::<WorthQueryInvariantProjectionTraversalDenial>()
            .expect("original traversal denial stays recoverable");
        assert_eq!(recovered.relation(), "links");

        let ok: HandlerResult<u32, ()> = Ok::<u32, HandlerExecutionDenial>(42).into();
        assert!(matches!(ok, HandlerResult::Completed(42)));
    }
}

impl<Domain> From<worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>
    for HandlerFailure<Domain>
{
    fn from(
        cause: worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial,
    ) -> Self {
        Self::Execution(cause.into())
    }
}
impl<Domain>
    From<worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial>
    for HandlerFailure<Domain>
{
    fn from(
        cause: worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    ) -> Self {
        Self::Execution(cause.into())
    }
}

use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;

use crate::domain_computation::primary_graph::handler::outcome::HandlerResult;

use crate::domain_computation::primary_graph::handler::outcome::HandlerFailure;
