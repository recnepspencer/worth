//! Authorizes each stage at the envelope's common admitted basis.
use super::erased::ErasedEditEntryCore;
use super::*;
use crate::application_entry::mutation::{
    authorization::WorthQueryBindingAdmission, WorthQueryApplicationMutationRequest,
};
use worth_query_execution::facade::application_installation::WorthQueryProgramOwner;
use worth_query_execution::publication_boundary::authored_edit::AuthoredStageDiscoveryContext;
type Failure = crate::application_entry::WorthQueryPerformedMutationExecutionDenial;

impl<S, I, R> TypedEntryExecution<S, I, R>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    I::Binding: ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        WorthQueryBindingAdmission<S, I::Binding>,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::Result: Send,
    <I::Binding as ApplicationMutationBinding<S>>::Denial: Send,
    <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding: ApplicationMutationScopeResolution<
        S,
        <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    >,
    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey: Send + Sync,
    R: EditStageOutputs<S, I::Binding>,
{
    pub(super) fn capture_admission<P>(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<
            ApplicationEditEnvelopeKey<
                <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
            >,
        >,
        source: &dyn super::super::source::EditStageSource<S, I>,
        core: ErasedEditEntryCore,
    ) -> Result<CapturedAuthoredEditStage<S>, WorthQueryEditEnvelopeExecutionDenial>
    where
        P: ApplicationProgramDefinition<S>,
    {
        let ordinal = core.ordinal;
        let refusal = |cause| core.refuse(cause);
        let request = WorthQueryApplicationMutationRequest::new(
            context.application,
            context.principal,
            context.scope,
            context.branch,
            self.intent.clone(),
        )
        .idempotency(key.key());
        let (_, owner) = request
            .select_envelope_owner::<P>(phase, program)
            .map_err(refusal)?;
        core.require_action(owner.contains_action::<I::Binding>())
            .map_err(refusal)?;
        R::require(program, &owner).map_err(refusal)?;
        let program = program.clone();
        let principal = context.principal.clone();
        let scope = context.scope.clone();
        let branch = context.branch;
        let intent = self.intent.clone();
        let mut staged_source =
            crate::application_entry::mutation::staged::WorthQueryStagedMutation::<S, I> {
                preconditions: self.controls.preconditions.clone(),
                source: None,
            };
        source.retain(&mut staged_source);
        let expected_source = staged_source.source;
        let preconditions = staged_source.preconditions;
        let limits = self.controls.producer_round_limits;
        let input = self.encoded_input().map_err(refusal)?.clone();
        let envelope_key = key.clone();
        let extension = self.commit_extension.clone();
        let admission_denial = self.admission_denial.clone();
        let admit = move |context: &AuthoredStageDiscoveryContext<'_, '_, '_, S>| {
            let prepared = (|| {
                if !std::ptr::eq(
                    context.application().installed_schema(),
                    program.runtime().installed_schema(),
                ) {
                    return Err(Failure::ForeignProgram);
                }
                let identities = envelope_key
                    .stage_with_encoded_input::<S, I::Binding>(&input, ordinal)
                    .map_err(|cause| {
                        Failure::Mutation(WorthQueryApplicationRequestMutationDenial::Identity(
                            cause,
                        ))
                    })?;
                let mut request = WorthQueryApplicationMutationRequest::new(
                    program.runtime(),
                    &principal,
                    &scope,
                    branch,
                    intent.clone(),
                )
                .preconditions(preconditions.clone())
                .idempotency(envelope_key.key());
                request.request.source = expected_source.clone();
                request
                    .require_workflow_transition()
                    .map_err(Failure::Mutation)?;
                let (selected, owner) =
                    request.select_envelope_owner::<P>(context.phase(), &program)?;
                core.require_action(owner.contains_action::<I::Binding>())?;
                R::require(&program, &owner)?;
                let (request, staged) = request.stage();
                <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission::prepare_selected(
                    context.phase(),
                    &request,
                    &identities,
                    staged,
                    &selected,
                )
                .map_err(Failure::Mutation)
            })()
            .map_err(|cause| core.retain_admission_denial(&admission_denial, cause))?;
            extension
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_insert(prepared.extension);
            Ok(
                AuthoredEditStageAdmission::new(prepared.admission, prepared.principal_identity)
                    .with_source_expectation(prepared.pending_source)
                    .with_producer_round_limits(limits.per_route(), limits.per_attempt()),
            )
        };
        let access = worth_query_execution::publication_boundary::program_publication_access();
        let original = self
            .original
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let stage = match original {
            Some(original) => CapturedAuthoredEditStage::capture_admitted_with::<I::Binding>(
                &access,
                context.application,
                key.clone(),
                self.encoded_input().map_err(refusal)?.clone(),
                ordinal,
                context.principal.clone(),
                original,
                admit,
                self.values.run.clone(),
            ),
            None => CapturedAuthoredEditStage::capture_with::<I::Binding>(
                &access,
                phase,
                context.application,
                key.clone(),
                self.encoded_input().map_err(refusal)?.clone(),
                ordinal,
                context.principal.clone(),
                admit,
                self.values.run.clone(),
            ),
        };
        let stage = stage.map_err(|cause| core.capture_refusal(cause, &self.admission_denial))?;
        R::dependencies(
            stage,
            context.application,
            self.encoded_input().map_err(refusal)?,
            &owner,
        )
        .map_err(refusal)
    }
}
