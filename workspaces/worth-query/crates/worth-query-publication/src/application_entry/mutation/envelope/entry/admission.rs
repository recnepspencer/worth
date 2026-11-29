//! Authorizes each stage at the envelope's common admitted basis.
use super::*;
use crate::application_entry::mutation::{
    authorization::WorthQueryBindingAdmission, WorthQueryApplicationMutationRequest,
};
use worth_query_execution::facade::application_installation::WorthQueryProgramOwner;
use worth_query_execution::publication_boundary::authored_edit::{
    AuthoredEditStageCapture as _, AuthoredEditStageContext,
};
type Failure = crate::application_entry::WorthQueryPerformedMutationExecutionDenial;

impl<S, I, R, E, KeyMode> TypedEntry<S, I, R, E, KeyMode>
where
    S: ApplicationSchema,
    E: super::super::source::EditStageSource<S, I>,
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
    pub(super) fn capture_admission<P, K>(
        &self,
        context: &EnvelopeContext<'_, S>,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        phase: &WorthQueryAdvancementPhase<'_>,
        key: &Arc<ApplicationEditEnvelopeKey<K>>,
        ordinal: usize,
    ) -> Result<CapturedAuthoredEditStage<S>, WorthQueryEditEnvelopeExecutionDenial>
    where
        P: ApplicationProgramDefinition<S>,
        K: serde::Serialize + Send + Sync + 'static,
        KeyMode: super::super::stage_key::EditStageKey<S, I::Binding, K>,
    {
        let refusal = |cause: Failure| {
            WorthQueryEditEnvelopeExecutionDenial::stage(ordinal, I::Binding::IDENTITY, cause)
        };
        let key = self.stage_key(key, ordinal).map_err(refusal)?;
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
        if !owner.contains_action::<I::Binding>() {
            return Err(refusal(Failure::Mutation(
                WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired,
            )));
        }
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
        self.source.retain(&mut staged_source);
        let expected_source = staged_source.source;
        let preconditions = staged_source.preconditions;
        let limits = self.controls.producer_round_limits;
        let input = self.encoded_input().map_err(refusal)?.clone();
        let envelope_key = key.clone();
        let extension = self.commit_extension.clone();
        let admission_denial = self.admission_denial.clone();
        let admit = move |context: &AuthoredEditStageContext<'_, '_, '_, S>| {
            let prepared = (|| {
                let identities = envelope_key
                    .stage_with_encoded_input::<S, I::Binding>(&input, ordinal)
                    .map_err(|cause| {
                        Failure::Mutation(WorthQueryApplicationRequestMutationDenial::Identity(
                            cause,
                        ))
                    })?;
                let mut request = WorthQueryApplicationMutationRequest::new(
                    context.application(),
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
                if !owner.contains_action::<I::Binding>() {
                    return Err(Failure::Mutation(
                        WorthQueryApplicationRequestMutationDenial::ApplicationProgramRequired,
                    ));
                }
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
            .map_err(|cause| {
                use worth_query_execution::facade::primary_graph::{
                    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
                };
                admission_denial
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get_or_insert(cause);
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
                        ordinal,
                        binding: I::Binding::IDENTITY,
                    },
                    "authored stage admission",
                )
            })?;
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
            Some(original) => CapturedAuthoredEditStage::capture_admitted::<I::Binding>(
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
            None => CapturedAuthoredEditStage::capture::<I::Binding>(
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
        let stage = stage.map_err(|cause| match self.take_stage_admission_denial() {
            Some(original) => refusal(original),
            None => {
                WorthQueryEditEnvelopeExecutionDenial::stage(ordinal, I::Binding::IDENTITY, cause)
            }
        })?;
        R::dependencies(
            stage,
            context.application,
            self.encoded_input().map_err(refusal)?,
            &owner,
        )
        .map_err(refusal)
    }
}
