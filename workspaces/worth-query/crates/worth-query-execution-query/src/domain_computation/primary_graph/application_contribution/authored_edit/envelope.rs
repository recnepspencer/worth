//! Whole-envelope inspection stays governed by every real nominal admission.
use worth_query_execution_runtime::facade::ports::{
    ProductBranchInternalPort as _, ProductBranchLeaseInternalPort as _,
    ProductPublicationBindingInternalPort as _,
};
use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use worth_query_execution_contracts::facade::{WorthQueryAdvancementDenial, WorthQueryExpectedHead};
use crate::domain_computation::primary_graph::application_attempt::idempotency::envelope_candidates::EnvelopeCandidates;
use crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination;
use worth_query_declaration::facade::application_operation::ApplicationEditIntentIdentity;
pub(super) type Denial =
    worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;
pub(super) type Resolution =
    crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolution;

/// Request-local Unseen custody. Construction and its serialization stay at Query.
pub struct UnseenAuthoredEnvelope<'a> {
    pub(super) intent: ApplicationEditIntentIdentity,
    pub(in crate::domain_computation::primary_graph) coordination:
        &'a WorthQueryApplicationBranchCommitCoordination<'a>,
    pub(in crate::domain_computation::primary_graph) expected_head: Option<WorthQueryExpectedHead>,
    bindings: &'a [WorthQueryApplicationIdempotencyBinding],
}
impl UnseenAuthoredEnvelope<'_> {
    pub(in crate::domain_computation::primary_graph) fn admits(
        &self,
        binding: WorthQueryApplicationIdempotencyBinding,
    ) -> bool {
        self.bindings.iter().any(|candidate| {
            candidate.canonical_key() == binding.canonical_key()
                && candidate.has_same_intent(binding)
        })
    }
}
pub enum AuthoredEnvelopeResolution<'a> {
    Unseen(UnseenAuthoredEnvelope<'a>),
    Recorded(crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyResolution),
    Refused(WorthQueryApplicationCommitDenial),
    AdmissionBasisChanged(super::DeclaredEditStage),
}

/// Resolution-only admission must not resume another pending publication.
use worth_query_execution_attempt::facade::authored_resolution_purpose::AuthoredEnvelopeResolutionPurpose;

/// A resolution refusal retains the exact caller request or allocation cause.
#[derive(Debug)]
pub enum AuthoredEnvelopeResolutionDenial {
    Idempotency(Denial),
    Request(WorthQueryAdvancementDenial),
    Allocation(worth_execution::ExecutionAllocationDenial),
    Scratch(std::collections::TryReserveError),
}

impl From<Denial> for AuthoredEnvelopeResolutionDenial {
    fn from(cause: Denial) -> Self {
        Self::Idempotency(cause)
    }
}

worth_query_admission::query_denial_report!(
    AuthoredEnvelopeResolutionDenial,
    "query.edit.resolve",
    "The edit envelope could not resolve its original publication.",
    match {
        Self::Idempotency(cause) => (from cause),
        Self::Request(cause) => (from cause),
        Self::Allocation(cause) => (from cause),
        Self::Scratch(cause) => (Exhausted; cause),
    }
);

/// The callback cannot retain a coordination grant after the owning lane closes.
#[allow(clippy::too_many_arguments)]
pub fn with_resolved_edit_envelope<S: ApplicationSchema, R, E>(
    _access: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
    phase: &WorthQueryAdvancementPhase<'_>,
    application: &dyn crate::ports::ApplicationRuntimeRef<S>,
    target: crate::basis::WorthQueryProductBranch,
    intent: ApplicationEditIntentIdentity,
    purpose: AuthoredEnvelopeResolutionPurpose,
    expected_head: Option<WorthQueryExpectedHead>,
    capture: impl FnOnce() -> Result<Vec<CapturedAuthoredEditStage<S>>, E>,
    proceed: impl FnOnce(
        Vec<CapturedAuthoredEditStage<S>>,
        AuthoredEnvelopeResolution<'_>,
    ) -> Result<R, E>,
) -> Result<Result<R, E>, AuthoredEnvelopeResolutionDenial> {
    let application = application.runtime_inner();
    let execution = phase
        .checked_execution_request_for(application.product_runtime())
        .map_err(AuthoredEnvelopeResolutionDenial::Request)?;
    let lane = application
        .primary_provider
        .application_branch_commit_lane_for_occurrence(target.occurrence());
    // An exact-head envelope must capture all nominal admissions under one
    // writer, so a racing commit cannot split the basis before key resolution.
    let coordination = expected_head.map(|_| lane.enter());
    let stages = match capture() {
        Ok(stages) => stages,
        Err(denial) => return Ok(Err(denial)),
    };
    let first = stages.first().ok_or_else(Denial::foreign_admission)?;
    if let Some(stage) = stages
        .iter()
        .skip(1)
        .find(|stage| !stage.same_admitted_basis(first))
    {
        let subject = stage.subject();
        return Ok(proceed(
            stages,
            AuthoredEnvelopeResolution::AdmissionBasisChanged(subject),
        ));
    }
    if stages.iter().enumerate().any(|(index, stage)| {
        stages[..index]
            .iter()
            .any(|earlier| earlier.identity == stage.identity)
    }) {
        return Err(Denial::foreign_admission().into());
    }
    let context = AuthoredEditStageContext { phase, application };
    let product = first.executor.product(&context)?;
    if product.observation() != &first.before {
        return Err(Denial::foreign_admission().into());
    }
    let coordination = coordination.unwrap_or_else(|| lane.enter());
    if !coordination.admits(product.observation()) {
        return Err(Denial::foreign_admission().into());
    }
    let capacity = || {
        Denial::from_provider(worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial::RetentionCapacityExhausted)
    };
    let bytes = stages
        .len()
        .checked_mul(size_of::<WorthQueryApplicationIdempotencyBinding>())
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(capacity)?;
    let _memory = execution
        .allocation_policy()
        .reserve_memory(bytes)
        .map_err(AuthoredEnvelopeResolutionDenial::Allocation)?;
    let mut bindings = Vec::new();
    bindings
        .try_reserve_exact(stages.len())
        .map_err(AuthoredEnvelopeResolutionDenial::Scratch)?;
    if bindings.capacity() != stages.len() {
        return Err(capacity().into());
    }
    let publication = product.publication_binding();
    let resolution = govern(
        &stages,
        &context,
        &coordination,
        intent,
        &mut bindings,
        &mut |bindings| {
            let candidates = EnvelopeCandidates::new(bindings).map_err(Denial::from_provider)?;
            PredicatePreparationRetirement::in_branch(&coordination, |retired| {
                application
                    .primary_provider
                    .resolve_envelope_idempotency_at_product(
                        &execution,
                        &candidates,
                        &publication,
                        purpose,
                        retired,
                    )
                    .map_err(Denial::from_provider)
            })
        },
    )?;
    if matches!(resolution, Resolution::Absent) {
        // Key resolution may finish pending publication. Check the exact head
        // now, with branch coordination held through candidate publication.
        if purpose == AuthoredEnvelopeResolutionPurpose::Execute
            && let Some(expected) = expected_head
            && !matches_expected_head(&publication, expected)
        {
            return Ok(proceed(
                stages,
                AuthoredEnvelopeResolution::Refused(
                    WorthQueryApplicationCommitDenial::expected_head_moved(),
                ),
            ));
        }
        return Ok(proceed(
            stages,
            AuthoredEnvelopeResolution::Unseen(UnseenAuthoredEnvelope {
                intent,
                coordination: &coordination,
                expected_head,
                bindings: &bindings,
            }),
        ));
    }
    let resolution = application.envelope_resolution(resolution, &publication)?;
    Ok(proceed(
        stages,
        AuthoredEnvelopeResolution::Recorded(resolution),
    ))
}

fn matches_expected_head(
    publication: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    expected: WorthQueryExpectedHead,
) -> bool {
    let matches = |head: &worth_runtime_world::facade::ProductBranchObservation| {
        expected.matches(
            head.lifecycle_incarnation(),
            head.selected_commit(),
            head.reference_generation().get(),
        )
    };
    let retained = publication.observation();
    matches(retained)
        && publication
            .observation_port()
            .observe_product_branch_occurrence(retained.lifecycle_incarnation())
            .is_ok_and(|head| matches(&head))
}

fn govern<S: ApplicationSchema>(
    stages: &[CapturedAuthoredEditStage<S>],
    context: &AuthoredEditStageContext<'_, '_, '_, S>,
    coordination: &WorthQueryApplicationBranchCommitCoordination<'_>,
    intent: ApplicationEditIntentIdentity,
    bindings: &mut Vec<WorthQueryApplicationIdempotencyBinding>,
    resolve: &mut dyn FnMut(
        &[WorthQueryApplicationIdempotencyBinding],
    ) -> Result<Resolution, Denial>,
) -> Result<Resolution, Denial> {
    let Some((first, rest)) = stages.split_first() else {
        return resolve(bindings);
    };
    first
        .executor
        .govern_envelope(context, coordination, intent, &mut |binding| {
            bindings.push(binding);
            // Each nominal inspection proof remains live around the shared read.
            govern(rest, context, coordination, intent, bindings, resolve)
        })
}
