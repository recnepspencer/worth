//! Ordered stages use the original C admission or readmit at C after abandonment.
use super::capture::TypedStage;
use super::*;
use worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

#[derive(Clone, Copy)]
pub(in crate::domain_computation::primary_graph) enum AuthoredCandidateRound {
    Initial,
    ColdRetry,
}

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> TypedStage<S, B> {
    pub(super) fn bind_corrective_identity(
        &self,
        binding: WorthQueryApplicationIdempotencyBinding,
    ) -> WorthQueryApplicationIdempotencyBinding {
        self.correction
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map_or(binding, |intent| intent.bind_idempotency(binding))
    }
    pub(super) fn execution_admission(
        &self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        round: AuthoredCandidateRound,
    ) -> Result<AuthoredEditStageAdmission<S, B>, WorthQueryOutputDemandDenial> {
        if !self.ordered.load(std::sync::atomic::Ordering::Relaxed) {
            return (self.admit)(context);
        }
        let refuse = |detail: String| {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                format!("stage {} {}: {detail}", self.ordinal, B::IDENTITY),
            )
        };
        let retained = self
            .original_admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(retained) = retained else {
            if matches!(round, AuthoredCandidateRound::Initial) {
                return Err(refuse(
                    "the positioned candidate was already consumed".into(),
                ));
            }
            // Native discarded the prior D image and its writer. The captured
            // request obtains a new admission from the original committed C.
            let admission = (self.admit)(context)?;
            if admission
                .operation
                .graph_work()
                .mutation_product()
                .is_none_or(|product| product.observation() != &self.before)
            {
                return Err(refuse(
                    "the positioned retry changed the admitted C basis".into(),
                ));
            }
            return Ok(admission);
        };
        // This scalar is data retained beside the genuine original admission.
        let principal =
            B::PrincipalIdentityBinding::decode(&self.principal_value).map_err(|cause| {
                refuse("retained principal identity".into()).with_authored_stage_cause(
                    super::stage_encoding_denial::StageEncodingDenial::RetainedPrincipal(cause),
                )
            })?;
        Ok(AuthoredEditStageAdmission {
            producer_round_limits: retained.producer_round_limits,
            operation: retained.operation,
            principal,
            pending_source: retained.pending_source,
        })
    }
}
