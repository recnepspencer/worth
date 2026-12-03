//! Typed C admission and D execution use the existing mutation entry owners.
use super::erased::ErasedEditEntryCore;
use super::*;
use crate::application_entry::mutation::{
    preparation::CandidatePreparation, WorthQueryApplicationMutationRequest,
};
type Failure = crate::application_entry::WorthQueryPerformedMutationExecutionDenial;
impl<S, P, K, I, R, E, KeyMode> EditEntry<S, P, K> for TypedEntry<S, I, R, E, KeyMode>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    E: super::super::source::EditStageSource<S, I>,
    I: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    I::Binding: ApplicationMutationBinding<S> + ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        crate::application_entry::mutation::authorization::WorthQueryBindingAdmission<
            S,
            I::Binding,
        >,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::Result: Send,
    <I::Binding as ApplicationMutationBinding<S>>::Denial: Send,
    <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding: ApplicationMutationScopeResolution<
        S,
        <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    >,
    KeyMode: super::super::stage_key::EditStageKey<S, I::Binding, K>,
    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey: Send + Sync,
    K: serde::Serialize + Send + Sync + 'static,
    R: EditStageOutputs<S, I::Binding>,
{
    fn binding(&self) -> &'static str {
        I::Binding::IDENTITY
    }
    fn take_admission_denial(&self) -> Option<Failure> {
        self.execution.take_stage_admission_denial()
    }
    fn intent(
        &self,
        context: &EnvelopeContext<'_, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<ApplicationEditStageIntent, Failure> {
        let key = self.stage_key(key, ordinal)?;
        let access = worth_query_execution::publication_boundary::program_publication_access();
        let input = context.application
            .capture_operation_input_in_advancement::<<I::Binding as ApplicationMutationBinding<S>>::InputBinding>(
                phase, &access, context.scope, self.execution.intent.input(),
            )
            .map_err(|cause| Failure::Mutation(WorthQueryApplicationRequestMutationDenial::InputCapture(cause)))?;
        let input = self.execution.input.get_or_init(|| input);
        Ok(ApplicationEditStageIntent::new::<S, I::Binding, R>(input).with_stage_key(key))
    }
    fn retain_commit(&self) {
        self.execution.values.retain_commit();
    }

    fn take_failure(
        &self,
        brand: &Arc<()>,
        outcome: WorthQueryApplicationUncommitted,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryApplicationUncommitted> {
        match self.execution.values.take_run() {
            Some(AuthoredStageRun::DomainDenied { identity, denial }) => {
                let domain_refusal_code =
                    crate::domain_refusal_code::stock_domain_refusal_code(&denial);
                self.execution.values.retain_denial(denial);
                Ok(WorthQueryEditEnvelopeOutcome::DomainDenied(
                    WorthQueryEditStageDomainDenial {
                        identity,
                        binding: I::Binding::IDENTITY,
                        brand: brand.clone(),
                        outcome: Some(outcome),
                        domain_refusal_code,
                    },
                ))
            }
            Some(AuthoredStageRun::ExecutionDenied(failure)) => {
                Ok(WorthQueryEditEnvelopeOutcome::StageExecutionDenied(
                    WorthQueryEditStageExecutionDenial { failure, outcome },
                ))
            }
            Some(AuthoredStageRun::Candidate(_)) | None => Err(outcome),
        }
    }

    fn descriptor(
        &self,
    ) -> worth_query_declaration::facade::application_operation::ApplicationMutationBindingDescriptor
    {
        <I::Binding as ApplicationMutationBinding<S>>::descriptor()
    }
    fn secondary(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<CapturedAuthoredEditStage<S>, WorthQueryEditEnvelopeExecutionDenial> {
        let core = ErasedEditEntryCore::new(ordinal, I::Binding::IDENTITY);
        let key = self
            .stage_key(key, ordinal)
            .map_err(|cause| core.refuse(cause))?;
        self.execution
            .capture_admission(context, program, phase, key, &self.source, core)
    }
    fn execute_prefix(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
        unseen: &UnseenAuthoredEnvelope<'_>,
        envelope_intent: ApplicationEditIntentIdentity,
        stages: Vec<CapturedAuthoredEditStage<S>>,
        brand: Arc<()>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial> {
        let core = ErasedEditEntryCore::new(ordinal, I::Binding::IDENTITY);
        let key = self
            .stage_key(key, ordinal)
            .map_err(|cause| core.refuse(cause))?;
        self.execution.execute_prefix(
            context,
            program,
            phase,
            key,
            core,
            unseen,
            envelope_intent,
            stages,
            brand,
        )
    }
}

impl<S, I, R> TypedEntryExecution<S, I, R>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    I::Binding: ApplicationMutationBinding<S> + ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        crate::application_entry::mutation::authorization::WorthQueryBindingAdmission<
            S,
            I::Binding,
        >,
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
    fn execute_prefix<P: ApplicationProgramDefinition<S>>(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &ApplicationEditEnvelopeKey<
            <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
        >,
        core: ErasedEditEntryCore,
        unseen: &UnseenAuthoredEnvelope<'_>,
        envelope_intent: ApplicationEditIntentIdentity,
        stages: Vec<CapturedAuthoredEditStage<S>>,
        brand: Arc<()>,
    ) -> Result<WorthQueryEditEnvelopeOutcome, WorthQueryEditEnvelopeExecutionDenial> {
        let ordinal = core.ordinal;
        let refusal = |cause| core.refuse(cause);
        let request = WorthQueryApplicationMutationRequest::new(
            context.application,
            context.principal,
            context.scope,
            context.branch,
            self.intent.clone(),
        )
        .producer_round_limits(self.controls.producer_round_limits)
        .idempotency(key.key());
        let (_selected, owner) = request
            .select_envelope_owner::<P>(phase, program)
            .map_err(refusal)?;
        R::require(program, &owner).map_err(refusal)?;
        let identities = key
            .stage_with_encoded_input::<S, I::Binding>(
                self.encoded_input().map_err(refusal)?,
                ordinal,
            )
            .map_err(|cause| {
                core.mutation_refusal(WorthQueryApplicationRequestMutationDenial::Identity(cause))
            })?;
        let stage_identity = *identities
            .edit_stage_identity()
            .ok_or_else(|| refusal(Failure::ForeignProgram))?;
        request
            .require_workflow_transition()
            .map_err(|cause| core.mutation_refusal(cause))?;
        let extension = core.prefix_extension(&self.commit_extension, envelope_intent)?;
        let capture = stages
            .first()
            .ok_or_else(|| refusal(Failure::ForeignProgram))?;
        let (completed, work) = capture
            .prepare_prefix_candidate::<I::Binding>(
                &worth_query_execution::publication_boundary::program_publication_access(),
                phase,
                context.application,
                unseen,
            )
            .map_err(|cause| core.capture_refusal(cause, &self.admission_denial))?;
        let execution = core.execution(phase, context.application.product_runtime())?;
        let prepared = request
            .prepare_resolved_envelope_candidate(
                phase,
                identities,
                extension,
                completed,
                work,
                execution.allocation_policy(),
            )
            .map_err(|cause| core.mutation_refusal(cause))?;
        let candidate = match prepared {
            CandidatePreparation::Prepared(candidate) => candidate,
            CandidatePreparation::Settled(outcome) => {
                return Ok(super::super::outcome::settled(
                    ordinal,
                    stage_identity,
                    I::Binding::IDENTITY,
                    brand,
                    &self.values,
                    outcome,
                ))
            }
        };
        let execution = core.execution(phase, context.application.product_runtime())?;
        let captured = R::capture(
            candidate.program.with_authored_edit_stages(
                &worth_query_execution::publication_boundary::program_publication_access(),
                stages,
            ),
            &execution,
            context.application,
            self.encoded_input().map_err(refusal)?,
            &owner,
        )
        .map_err(refusal)?;
        let binding = candidate.extension.apply(
            WorthQueryApplicationIdempotencyBinding::for_mutation_identities(&candidate.identities),
        );
        let commit = R::commit(
            program,
            phase,
            &owner,
            captured,
            &candidate.identities,
            binding,
            unseen,
            execution.allocation_policy(),
        );
        let mut result = Some(candidate.result);
        Ok(ErasedEditEntryCore::land_prefix(
            commit,
            brand,
            &mut |receipt| {
                *self
                    .values
                    .run
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(AuthoredStageRun::Candidate(RetainedAuthoredStageResult {
                        result: result.take().expect("live prefix is retained once"),
                        identity: stage_identity,
                        receipt: Some(receipt.clone()),
                    }));
            },
        ))
    }
}

impl<S, I, R, E, KeyMode> TypedEntry<S, I, R, E, KeyMode>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone,
{
    pub(super) fn stage_key<K>(
        &self,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<
        &Arc<
            ApplicationEditEnvelopeKey<
                <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey,
            >,
        >,
        Failure,
    >
    where
        KeyMode: super::super::stage_key::EditStageKey<S, I::Binding, K>,
    {
        self.key
            .get_or_init(|| self.key_mode.resolve(key, ordinal))
            .as_ref()
            .map_err(|cause| {
                Failure::Mutation(WorthQueryApplicationRequestMutationDenial::Identity(
                    cause.clone(),
                ))
            })
    }
}

impl<S, I, R> TypedEntryExecution<S, I, R>
where
    S: ApplicationSchema,
    I: ApplicationMutationIntent<S>,
{
    fn take_stage_admission_denial(&self) -> Option<Failure> {
        ErasedEditEntryCore::take_admission_denial(&self.admission_denial)
    }

    pub(super) fn encoded_input(
        &self,
    ) -> Result<
        &ApplicationEncodedInput<<I::Binding as ApplicationMutationBinding<S>>::InputBinding>,
        Failure,
    > {
        self.input.get().ok_or(Failure::ForeignProgram)
    }
}
