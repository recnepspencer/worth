//! Seals the actual prepared native body once, at its retained occurrence snapshot.
use super::super::WorthQueryApplicationEffectProgram;
use super::subject_binding::CapturedSubject;
use super::{identity, SealedSigningContext};
use crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload;
use crate::domain_computation::primary_graph::application_contribution::QueryRequestExecution;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_foundational::facade::CanonicalDigestId;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_query_admission::facade::authentication_event::{
    WorthQueryAuthenticationEventDenial, WorthQueryAuthenticationEventIntent,
};
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIdentities, ApplicationMutationScopeBinding,
    },
    application_schema::{ApplicationSchema, ApplicationSigningProvenanceMetadata},
};
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::{
    execution_for, execution_request_for,
};

use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_query_installation::facade::WorthQueryCanonicalWorkEvidence;
use worth_relational::facade::identity::EntityId;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub type BodyCandidate<Schema, Binding> = WorthQueryApplicationEffectProgram<Schema, <Binding as ApplicationMutationBinding<Schema>>::Operation, <Binding as ApplicationMutationBinding<Schema>>::Input, <<Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope>;

/// Why the native owner could not seal a signed creation at its retained occurrence.
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::signed_creation::WorthQuerySignedCreationPreparationDenial;
type Denial = WorthQuerySignedCreationPreparationDenial;

pub fn seal<Schema: ApplicationSchema, Binding: ApplicationMutationBinding<Schema>>(
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    candidate: BodyCandidate<Schema, Binding>,
    identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
) -> Result<BodyCandidate<Schema, Binding>, Denial> {
    let Some(state) = candidate.read_set().signed_creation() else {
        return Ok(candidate);
    };
    if state.sealed.is_some() {
        return Err(Denial::CandidateMismatch);
    }
    let execution = execution_for(phase, &application.runtime.product_runtime)
        .map_err(|cause| Denial::Execution(cause.into()))?;
    let candidate = super::super::signing_lifecycle::capture_signing(execution, candidate)?;
    let (mut candidate, dependencies_memory) = super::dependencies::capture(execution, candidate)?;
    let state = candidate
        .read_set()
        .signed_creation()
        .ok_or(Denial::CandidateMismatch)?;
    let request = execution_request_for(phase, &application.runtime.product_runtime)
        .map_err(|_| Denial::CandidateMismatch)?;
    candidate
        .read_set()
        .admission()
        .validate_current_authority()
        .map_err(|cause| {
            Denial::Attempt(WorthQueryApplicationAttemptDenial::request_authority_lost(
                cause,
            ))
        })?;
    let support = application
        .installed_program_support()
        .ok_or(Denial::OwnerUnavailable)?;
    let occurrence =
        super::super::provider_execution::resolve_occurrence_program(&request, support, &candidate)
            .map_err(Denial::Commit)?;
    let revision = *occurrence.entry().revision();
    let owner = application
        .signing_owners
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&revision)
        .cloned()
        .ok_or(Denial::OwnerUnavailable)?;
    let principal = candidate
        .read_set()
        .admission()
        .signed_creation_principal()
        .map(Arc::clone)
        .ok_or(Denial::Authentication(
            WorthQueryAuthenticationEventDenial::PrincipalMismatch,
        ))?;
    let revision_text = revision.to_string();
    let metadata = ApplicationSigningProvenanceMetadata {
        program_revision: revision_text,
        operation: candidate.read_set().admission().operation().to_owned(),
        binding: Binding::IDENTITY.to_owned(),
        signer_issuer: principal.issuer().to_owned(),
        signer_subject: principal.subject().to_owned(),
        purpose: state.slot.spec.purpose().to_owned(),
        verification_configuration: owner.metadata().verification_configuration().to_owned(),
        clock_source: owner.metadata().clock_source().to_owned(),
        clock_timeline: owner.metadata().clock_timeline().to_owned(),
    };
    let super::super::WorthQueryApplicationRealizedEffect::CreateEntity { fields, .. } = candidate
        .effects()
        .get(state.slot.effect)
        .ok_or(Denial::CandidateMismatch)?
    else {
        return Err(Denial::CandidateMismatch);
    };
    if fields.contains_key(&state.slot.field) {
        return Err(Denial::CandidateMismatch);
    }
    let subject = candidate.read_set().admission().scope_entity_id();
    let signer = candidate.read_set().admission().graph_work().principal();
    let subject_binding = execution
        .decision_stage(|context| {
            super::subject_binding::capture::<Schema, Binding>(&candidate, &request, context)
        })
        .map_err(|cause| Denial::Execution(cause.into()))??;
    let ((coverage, coverage_work), (effect_identity, candidate_work)) = seal_body_identities(
        execution,
        &request,
        &subject_binding,
        fields,
        subject,
        candidate.read_set().facts(),
        candidate.effects(),
    )?;
    let operation_meaning = *candidate
        .read_set()
        .admission()
        .installed_operation_identity_bytes();
    let observation = if !matches!(
        subject_binding,
        super::subject_binding::CapturedSubject::Authentication
    ) {
        let (digest, work) = seal_observation(
            execution,
            &request,
            operation_meaning,
            candidate.read_set().facts(),
        )?;
        candidate
            .read_set_mut()
            .admission_mut()
            .retain_execution_canonical_work(work);
        Some(digest)
    } else {
        None
    };
    let purpose = candidate
        .read_set()
        .signed_creation()
        .ok_or(Denial::CandidateMismatch)?
        .slot
        .spec
        .purpose();
    let (intent, signing_work) = seal_intent(
        execution,
        &request,
        SigningIntentInputs {
            revision,
            binding: Binding::IDENTITY,
            purpose,
            operation_meaning,
            logical_request: *identities.key_identity(),
            input: *identities.input_identity(),
            coverage,
            effect_identity,
            observation,
            signer,
            metadata: &metadata,
            subject_binding: &subject_binding,
        },
    )?;
    for work in [coverage_work, candidate_work, signing_work] {
        candidate
            .read_set_mut()
            .admission_mut()
            .retain_execution_canonical_work(work);
    }
    candidate
        .read_set_mut()
        .signed_creation_mut()
        .as_mut()
        .ok_or(Denial::CandidateMismatch)?
        .sealed = Some(SealedSigningContext {
        subject_binding,
        _dependencies_memory: dependencies_memory,
        owner,
        principal,
        intent,
        metadata,
        logical_request: *identities.key_identity(),
        input: *identities.input_identity(),
        operation_meaning,
        effect_identity,
        subject,
        signer,
    });
    Ok(candidate)
}

type SealedDigest = ([u8; 32], WorthQueryCanonicalWorkEvidence);

fn seal_body_identities(
    execution: &QueryRequestExecution<'_>,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    subject_binding: &CapturedSubject,
    fields: &BTreeMap<AspectFieldLocator, AspectValue>,
    subject: EntityId,
    facts: &FactPayload,
    effects: &[super::super::WorthQueryApplicationRealizedEffect],
) -> Result<(SealedDigest, SealedDigest), Denial> {
    let (coverage, coverage_work) = execution
        .decision_stage(|context| {
            context.checkpoint(1).map_err(stopped)?;
            match subject_binding {
                CapturedSubject::Scope(dependencies) => {
                    identity::certified_subject(fields, subject, dependencies, request, context)
                }
                CapturedSubject::Graph {
                    dependencies,
                    selections,
                } => identity::certified_graph_subject(
                    fields,
                    subject,
                    dependencies,
                    selections,
                    request,
                    context,
                ),
                CapturedSubject::Authentication => {
                    identity::subject(fields, subject, facts, request, context)
                }
            }
        })
        .map_err(|cause| Denial::Execution(cause.into()))??;
    let (effect_identity, candidate_work) = execution
        .decision_stage(|context| {
            context.checkpoint(1).map_err(stopped)?;
            identity::candidate(effects, request, context)
        })
        .map_err(|cause| Denial::Execution(cause.into()))??;
    Ok(((coverage, coverage_work), (effect_identity, candidate_work)))
}

fn seal_observation(
    execution: &QueryRequestExecution<'_>,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    operation_meaning: [u8; 32],
    facts: &FactPayload,
) -> Result<SealedDigest, Denial> {
    execution
        .decision_stage(|context| {
            super::super::dependency_identity::authentication_observation_identity(
                operation_meaning,
                facts,
                request,
                context,
            )
        })
        .map_err(|cause| Denial::Execution(cause.into()))?
}

struct SigningIntentInputs<'a> {
    revision: worth_query_declaration::facade::application_program::ApplicationProgramRevision,
    binding: &'static str,
    purpose: &'a str,
    operation_meaning: [u8; 32],
    logical_request: [u8; 32],
    input: [u8; 32],
    coverage: [u8; 32],
    effect_identity: [u8; 32],
    observation: Option<[u8; 32]>,
    signer: EntityId,
    metadata: &'a ApplicationSigningProvenanceMetadata,
    subject_binding: &'a CapturedSubject,
}

fn seal_intent(
    execution: &QueryRequestExecution<'_>,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    inputs: SigningIntentInputs<'_>,
) -> Result<
    (
        WorthQueryAuthenticationEventIntent,
        WorthQueryCanonicalWorkEvidence,
    ),
    Denial,
> {
    let (signing, signing_work) = execution
        .decision_stage(|context| {
            context.checkpoint(0).map_err(stopped)?;
            let mut signing = identity::IdentityEntries::new();
            signing.text("program", inputs.revision.to_string());
            signing.text("binding", inputs.binding);
            signing.text("purpose", inputs.purpose);
            signing.digest("operation", inputs.operation_meaning);
            signing.digest("logical-request", inputs.logical_request);
            signing.digest("input", inputs.input);
            signing.digest("subject", inputs.coverage);
            signing.digest("candidate", inputs.effect_identity);
            if let Some(observation) = inputs.observation {
                signing.digest("observation", observation);
            }
            signing.entity("signer", inputs.signer);
            signing.text("external-issuer", inputs.metadata.signer_issuer.as_str());
            signing.text("external-subject", inputs.metadata.signer_subject.as_str());
            signing.derive(
                if matches!(inputs.subject_binding, CapturedSubject::Graph { .. }) {
                    "worth-query-signed-certified-creation-intent-v3"
                } else if inputs.observation.is_some() {
                    "worth-query-signed-certified-creation-intent-v2"
                } else {
                    "worth-query-signed-creation-intent-v1"
                },
                request,
                context,
            )
        })
        .map_err(|cause| Denial::Execution(cause.into()))??;
    let intent = WorthQueryAuthenticationEventIntent::new(
        inputs.purpose,
        CanonicalDigestId::new(signing),
        CanonicalDigestId::new(inputs.coverage),
    )
    .map_err(|_| Denial::CandidateMismatch)?;
    Ok((intent, signing_work))
}

fn stopped(cause: worth_execution::MapKernelStop) -> Denial {
    Denial::Execution(
        crate::domain_computation::primary_graph::application_contribution::advancement_kernel_stop(
            cause,
        ),
    )
}

pub fn intent<Schema, Operation, Input, Scope>(
    candidate: &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
) -> Option<&WorthQueryAuthenticationEventIntent> {
    candidate
        .read_set()
        .signed_creation()
        .as_ref()?
        .sealed
        .as_ref()
        .map(|context| &context.intent)
}

pub fn sign<Schema, Operation, Input, Scope>(
    candidate: &mut WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    event: &worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEvent<
        Schema,
    >,
    principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
) -> Result<(), WorthQueryAuthenticationEventDenial> {
    let request = candidate
        .read_set()
        .admission()
        .publication_request()
        .clone();
    let state = candidate
        .read_set_mut()
        .signed_creation_mut()
        .as_mut()
        .ok_or(WorthQueryAuthenticationEventDenial::MissingSigningProof)?;
    let sealed = state
        .sealed
        .as_ref()
        .ok_or(WorthQueryAuthenticationEventDenial::MissingSigningProof)?;
    if state.authentication.is_some() {
        return Err(WorthQueryAuthenticationEventDenial::EventUnavailable);
    }
    if principal.identity() != sealed.principal.as_ref() {
        return Err(WorthQueryAuthenticationEventDenial::PrincipalMismatch);
    }
    state.authentication = Some(sealed.owner.consume_for_signing(
        event,
        principal,
        &sealed.intent,
        &request,
    )?);
    Ok(())
}
