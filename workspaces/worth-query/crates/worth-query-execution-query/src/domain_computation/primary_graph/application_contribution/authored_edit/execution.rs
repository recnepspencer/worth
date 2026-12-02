//! Each retry creates real C admission and reads D through the shared handler path.
use super::capture::TypedStage;
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    self, CommitPreparedCoupledWriter, InspectedAuthoredApplication, InspectedCoupledWriter,
};
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};
impl<S, B> AuthoredEditStageExecutor<S> for TypedStage<S, B>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    B::Input: Clone + Send + Sync,
    B::IdempotencyKey: Send + Sync,
    B::Result: Send,
    B::Denial: Send,
{
    fn order_authored(&self) {
        self.ordered
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    fn bind_correction(
        &self,
        intent: crate::domain_computation::primary_graph::WorthQueryCorrectionIntent,
    ) {
        *self
            .correction
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(intent);
    }
    fn product(
        &self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
    ) -> Result<crate::basis::WorthQueryProductBranchLease, super::envelope::Denial> {
        self.envelope_product(context)
    }
    fn plan(
        &self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        unseen: &UnseenAuthoredEnvelope<'_>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        self.plan_candidate(context, unseen)
    }
    fn footprint(&self) -> Option<super::planning::Footprint> {
        self.planning
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .support
            .clone()
    }
    fn discard_plan(&self) {
        *self
            .planning
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Default::default();
    }
    fn prefix_candidate(
        &self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        unseen: &UnseenAuthoredEnvelope<'_>,
    ) -> Result<Box<dyn Any + Send>, WorthQueryOutputDemandDenial> {
        self.take_prefix_candidate(context, unseen)
            .map(|candidate| Box::new(candidate) as Box<dyn Any + Send>)
    }
    fn govern_envelope(
        &self,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        intent: worth_query_declaration::facade::application_operation::ApplicationEditIntentIdentity,
        next: &mut dyn FnMut(
            WorthQueryApplicationIdempotencyBinding,
        )
            -> Result<super::envelope::Resolution, super::envelope::Denial>,
    ) -> Result<super::envelope::Resolution, super::envelope::Denial> {
        self.inspect_envelope(context, coordination, intent, next)
    }
    fn prepare<'run>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &AuthoredEditStageContext<'_, 'run, '_, S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        before: &crate::basis::WorthQueryProductBranchLease,
        before_pin: &RelationalPinnedRead,
        candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        participants: &dyn crate::domain_computation::primary_graph::provider::AppliedOutputParticipants,
        assembly: &worth_relational::facade::mvcc::RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<InspectedAuthoredApplication<'run>, WorthQueryOutputDemandDenial> {
        // An abandoned cold candidate's successful value is provisional. Keep
        // a real refusal sticky, but never let an old success hide a later stop.
        {
            let mut retained = self
                .result
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if retained
                .as_ref()
                .is_some_and(|value| matches!(value, AuthoredStageRun::Candidate(_)))
            {
                *retained = None;
            }
        }
        let refuse = |detail: &'static str| {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                    ordinal: self.ordinal,
                    binding: B::IDENTITY,
                },
                detail,
            )
        };
        let stopped = |cause: WorthQueryApplicationCommitOutcome| {
            use crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted;
            let denial = refuse("authored stage protocol");
            match cause.landed() {
                Err(WorthQueryApplicationUncommitted::Denied(cause)) => {
                    denial.with_authored_stage_cause(cause)
                }
                Err(cause) => denial.with_uncommitted(cause),
                Ok(_) => denial,
            }
        };
        let mut admission = self.execution_admission(context)?;
        if admission.operation.scope_entity_id() != self.source {
            return Err(refuse(
                "the admitted stage source changed before candidate execution",
            ));
        }
        let identities = self
            .key
            .stage_with_encoded_input::<S, B>(&self.input, self.ordinal)
            .map_err(|cause| {
                refuse("authored stage identity").with_authored_stage_cause(
                    super::stage_encoding_denial::StageEncodingDenial::Identity(cause),
                )
            })?;
        let source_binding = admission.bind_source(
            WorthQueryApplicationIdempotencyBinding::for_authored_stage_identities(&identities)
                .ok_or_else(|| refuse("authored stage has no canonical position"))?,
        );
        admission.consume_source(context)?;
        let planned = self
            .planning
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .candidate
            .take();
        let outcome = if let Some((completed, _work)) = planned {
            Ok(HandlerResult::Completed(completed))
        } else {
            context
                .application
                .execute_authored_stage_handler::<B>(
                    context.phase,
                    &identities,
                    &admission.principal,
                    &self.principal,
                    admission.operation,
                    before,
                    Some((before_pin, candidate, participants, assembly)),
                    coordination,
                    execution.allocation_policy(),
                )
                .into_outcome()
        };
        let stopped_stage = |cause| {
            self.result
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_insert_with(|| {
                    AuthoredStageRun::ExecutionDenied(AuthoredStageExecutionDenial {
                        identity: self.identity,
                        binding: B::IDENTITY,
                        cause,
                    })
                });
            refuse("stage execution refused")
        };
        let mut completed = match outcome
            .map_err(|cause| stopped_stage(AuthoredStageExecutionCause::Request(cause)))?
        {
            HandlerResult::Completed(completed) => completed,
            HandlerResult::DomainDenied(denial) => {
                self.result
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get_or_insert_with(|| AuthoredStageRun::DomainDenied {
                        identity: self.identity,
                        denial,
                    });
                return Err(refuse("domain denial"));
            }
            HandlerResult::Cancelled => {
                return Err(stopped_stage(AuthoredStageExecutionCause::Cancelled))
            }
            HandlerResult::DeadlineExceeded => {
                return Err(stopped_stage(AuthoredStageExecutionCause::DeadlineExceeded))
            }
            HandlerResult::ExecutionDenied(cause) => {
                return Err(stopped_stage(AuthoredStageExecutionCause::Handler(cause)))
            }
        };
        if let Some(expected) = self.footprint() {
            if completed
                .candidate_footprint(execution)
                .map_err(|cause| refuse("candidate footprint").with_authored_stage_cause(cause))?
                .as_ref()
                != Some(&expected)
            {
                return Err(refuse("the cold candidate changed its admitted footprint"));
            }
            completed
                .require_planned_support(context.application, execution, Some(candidate))
                .map_err(|cause| {
                    refuse("planned authored support").with_authored_stage_cause(cause)
                })?;
        }
        let (program, result) = completed.into_parts();
        let program = program
            .retain_admitted_source_input::<B>(
                context.phase,
                context.application,
                identities.encoded_input(),
            )
            .map_err(|cause| {
                stopped_stage(AuthoredStageExecutionCause::Request(
                    crate::domain_computation::primary_graph::MutationHandlerExecutionDenial::Attempt(cause),
                ))
            })?;
        // Each stage is its own correction source (public #368), so it retains
        // the original program meaning of its occurrence exactly as a root entry does.
        let support = context
            .application
            .installed_program_support()
            .ok_or_else(|| stopped(WorthQueryApplicationCommitOutcome::Denied(
                crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::application_program_required(),
            )))?;
        let occurrence = application_attempt::provider_execution::program_occurrence_gate::resolve_occurrence_program(
            execution, support, &program,
        )
        .map_err(|denial| stopped(WorthQueryApplicationCommitOutcome::Denied(denial)))?;
        let program = program
            .retain_original_program(support, occurrence.entry().revision())
            .map_err(|denial| stopped(WorthQueryApplicationCommitOutcome::Denied(denial)))?;
        let binding = source_binding;
        let prepared = application_attempt::prepare_coupled_application::<S, B>(
            execution,
            context.phase,
            context.application,
            coordination,
            program,
            binding,
            None,
        )
        .map_err(stopped)?;
        let registered = application_attempt::register_coupled_application::<S, B>(
            execution,
            context.phase,
            context.application,
            prepared,
        )
        .map_err(stopped)?;
        let inspected = application_attempt::inspect_authored_application::<S, B>(
            execution,
            context.phase,
            context.application,
            registered,
            candidate,
        )
        .map_err(stopped)?;
        *self
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(AuthoredStageRun::Candidate(RetainedAuthoredStageResult {
                result,
                identity: self.identity,
                receipt: None,
            }));
        Ok(inspected)
    }
    fn prepare_commit<'run>(
        &self,
        writer: InspectedCoupledWriter<'run>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<CommitPreparedCoupledWriter<'run>, WorthQueryApplicationCommitOutcome> {
        writer
            .approve(execution, context.phase, context.application)?
            .prepare::<S, B>(execution, context.phase, context.application, coordination)
    }
    fn authorize(
        &self,
        writer: &CommitPreparedCoupledWriter<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial>
    {
        writer.authorize::<S, B>(execution, application, coordination)
    }
    fn complete(
        &self,
        writer: CommitPreparedCoupledWriter<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &AuthoredEditStageContext<'_, '_, '_, S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        unpublished: Option<&crate::domain_computation::WorthQueryProductUnpublishedApplication>,
    ) -> WorthQueryApplicationCommitOutcome {
        let outcome = writer.complete::<S, B>(
            execution,
            context.phase,
            context.application,
            coordination,
            unpublished,
        );
        if let WorthQueryApplicationCommitOutcome::Committed(receipt) = &outcome
            && let Some(value) = self
                .result
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut()
                .and_then(|value| match value {
                    AuthoredStageRun::Candidate(value) => Some(value),
                    _ => None,
                })
        {
            value.receipt = Some(receipt.clone());
        }
        outcome
    }
}
