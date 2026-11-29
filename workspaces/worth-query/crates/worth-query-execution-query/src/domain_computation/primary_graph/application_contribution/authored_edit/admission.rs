//! The typed evidence retained between stage capture and execution.
use super::*;

pub struct AuthoredEditStageAdmission<S: ApplicationSchema, B: ApplicationMutationBinding<S>> {
    pub(super) operation: AuthoredEditStageOperation<S, B>,
    pub(super) producer_round_limits: (std::num::NonZeroUsize, std::num::NonZeroUsize),
    pub(super) principal: B::PrincipalIdentity,
    pub(super) pending_source: Option<crate::domain_computation::primary_graph::WorthQueryPendingSourceExpectation<<B::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<S>>::Query>>,
}
impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> AuthoredEditStageAdmission<S, B> {
    pub fn new(
        operation: AuthoredEditStageOperation<S, B>,
        principal: B::PrincipalIdentity,
    ) -> Self {
        Self {
            operation,
            principal,
            pending_source: None,
            producer_round_limits:
                super::super::producer::synchronous_outputs::default_producer_round_bounds(),
        }
    }
    pub fn with_source_expectation(
        mut self,
        source: Option<crate::domain_computation::primary_graph::WorthQueryPendingSourceExpectation<<B::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<S>>::Query>>,
    ) -> Self {
        self.pending_source = source;
        self
    }
    pub fn with_producer_round_limits(
        mut self,
        per_route: std::num::NonZeroUsize,
        per_attempt: std::num::NonZeroUsize,
    ) -> Self {
        self.producer_round_limits = (per_route, per_attempt);
        self
    }
    pub(super) fn bind_source(
        &self,
        binding: WorthQueryApplicationIdempotencyBinding,
    ) -> WorthQueryApplicationIdempotencyBinding {
        self.pending_source.as_ref().map_or(binding, |source| {
            source.bound_source().bind_idempotency(binding)
        })
    }
    pub(super) fn consume_source(
        &mut self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        if let Some(source) = self.pending_source.take() {
            source
                .consume_into(context.application, context.phase, &mut self.operation)
                .map_err(|cause| {
                    WorthQueryOutputDemandDenial::new(
                        WorthQueryOutputDemandDenialKind::ForeignSource,
                        "authored stage source expectation",
                    )
                    .with_authored_stage_cause(cause)
                })?;
        }
        Ok(())
    }
}

pub(super) struct RetainedAuthoredAdmission<S: ApplicationSchema, B: ApplicationMutationBinding<S>> {
    pub(super) producer_round_limits: (std::num::NonZeroUsize, std::num::NonZeroUsize),
    pub(super) operation: AuthoredEditStageOperation<S, B>,
    pub(super) pending_source: Option<crate::domain_computation::primary_graph::WorthQueryPendingSourceExpectation<<B::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<S>>::Query>>,
}
