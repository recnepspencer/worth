use worth_query_declaration::facade::application_operation::{
    ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
    ApplicationMutationIdentities, ApplicationMutationIntent, ApplicationMutationScopeBinding,
    ApplicationMutationScopeResolution, ApplicationMutationSourceExpectation,
};
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationIdempotencyBinding,
    WorthQueryPrincipalResolutionMode, WorthQuerySelectedProductOperation,
};
use worth_query_installation::facade::ApplicationSchema;

use super::{
    commit_binding::WorthQueryCommitExtension, request::WorthQueryMutationExpectedSource,
    staged::WorthQueryStagedMutation, WorthQueryApplicationMutationRequest,
    WorthQueryApplicationMutationRequestWithIdempotency,
};
use crate::application_entry::WorthQueryApplicationRequestMutationDenial;

#[path = "authorization/authorized.rs"]
mod authorized;
mod preparation;
use authorized::AuthorizedMutation;
use preparation::prepare_authorized;
mod binding_dispatch;
mod capability;
pub use binding_dispatch::WorthQueryBindingAdmission;
pub(super) use capability::admit_capability_for_assessment;
pub(in crate::application_entry) use capability::prepare_capability_selected;

type IntentBinding<Schema, Intent> = <Intent as ApplicationMutationIntent<Schema>>::Binding;
type IntentPrincipal<Schema, Intent> =
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity;
type Preconditions<Schema, Intent> = TypedMutationPreconditions<
    Schema,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::Operation,
    MutationScope<Schema, IntentBinding<Schema, Intent>>,
>;
type MutationScope<Schema, Binding> =
    <<Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<
        Schema,
    >>::Scope;
pub(in crate::application_entry) type AdmittedMutation<Schema, Binding> =
    WorthQueryAdmittedApplicationOperation<
        Schema,
        <Binding as ApplicationMutationBinding<Schema>>::Operation,
        <Binding as ApplicationMutationBinding<Schema>>::Input,
        MutationScope<Schema, Binding>,
    >;

pub struct PreparedMutation<Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    pub(in crate::application_entry) principal_identity: Binding::PrincipalIdentity,
    pub(in crate::application_entry) admission: AdmittedMutation<Schema, Binding>,
    pub(in crate::application_entry) pending_source: Option<
        worth_query_execution::facade::primary_graph::WorthQueryPendingSourceExpectation<
            <Binding::SourceExpectation as ApplicationMutationSourceExpectation<Schema>>::Query,
        >,
    >,
    pub(in crate::application_entry) extension: WorthQueryCommitExtension,
    pub(in crate::application_entry) idempotency: WorthQueryApplicationIdempotencyBinding,
}

pub(super) fn assess<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &mut WorthQueryApplicationMutationRequest<
        '_,
        '_,
        '_,
        Schema,
        Intent,
        SourcePreparation,
    >,
) -> Result<(), WorthQueryApplicationRequestMutationDenial>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<Schema, IntentPrincipal<Schema, Intent>>,
{
    admit_for_assessment(phase, request).map(|_| ())
}

pub(super) fn admit_for_assessment<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &mut WorthQueryApplicationMutationRequest<
        '_,
        '_,
        '_,
        Schema,
        Intent,
        SourcePreparation,
    >,
) -> Result<
    AdmittedMutation<Schema, IntentBinding<Schema, Intent>>,
    WorthQueryApplicationRequestMutationDenial,
>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<Schema, IntentPrincipal<Schema, Intent>>,
{
    let preconditions = std::mem::take(&mut request.preconditions);
    authorize(phase, request, &preconditions).map(|authorized| authorized.admission)
}

pub(super) fn admit_for_assessment_selected<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &mut WorthQueryApplicationMutationRequest<
        '_,
        '_,
        '_,
        Schema,
        Intent,
        SourcePreparation,
    >,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
) -> Result<
    AdmittedMutation<Schema, IntentBinding<Schema, Intent>>,
    WorthQueryApplicationRequestMutationDenial,
>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<Schema, IntentPrincipal<Schema, Intent>>,
{
    let preconditions = std::mem::take(&mut request.preconditions);
    authorize_selected(phase, request, &preconditions, selected, None)
        .map(|authorized| authorized.admission)
}

fn authorize<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &WorthQueryApplicationMutationRequest<'_, '_, '_, Schema, Intent, SourcePreparation>,
    preconditions: &Preconditions<Schema, Intent>,
) -> Result<
    AuthorizedMutation<Schema, IntentBinding<Schema, Intent>>,
    WorthQueryApplicationRequestMutationDenial,
>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<Schema, IntentPrincipal<Schema, Intent>>,
{
    request
        .application
        .validate_application_advancement(phase)
        .map_err(|cause| {
            WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause.into())
        })?;
    let selected = request
        .application
        .on_branch(request.branch)
        .select(phase)
        .map_err(WorthQueryApplicationRequestMutationDenial::ProductSelection)?;
    authorize_selected(phase, request, preconditions, &selected, None)
}

use worth_query_execution::publication_boundary::WarmSessionAdmissionCache;

fn authorize_selected<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &WorthQueryApplicationMutationRequest<'_, '_, '_, Schema, Intent, SourcePreparation>,
    preconditions: &Preconditions<Schema, Intent>,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    cache: Option<&WarmSessionAdmissionCache>,
) -> Result<
    AuthorizedMutation<Schema, IntentBinding<Schema, Intent>>,
    WorthQueryApplicationRequestMutationDenial,
>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<Schema, IntentPrincipal<Schema, Intent>>,
{
    let binding = request
        .application
        .installed_schema()
        .installed_mutation_binding::<IntentBinding<Schema, Intent>>()
        .map_err(WorthQueryApplicationRequestMutationDenial::BindingInstallation)?;
    let principal = match cache {
        Some(cache) => selected.resolve_warm_session_principal(
            &worth_query_execution::publication_boundary::program_publication_access(),
            phase,
            binding.principal_binding(),
            request.principal,
            request.scope,
            cache,
        ),
        None => selected.resolve_authenticated_principal(
            phase,
            binding.principal_binding(),
            request.principal,
            request.scope,
            WorthQueryPrincipalResolutionMode::Ordinary,
        ),
    }
    .map_err(WorthQueryApplicationRequestMutationDenial::PrincipalResolution)?;
    let (scope_field, scope_value) = request
        .intent
        .scope_binding()
        .into_field_parts(principal.principal_identity());
    let principal_identity = principal.principal_identity().clone();
    let scope = selected
        .resolve_entity(
            phase,
            scope_field,
            scope_value,
            request.scope,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .map_err(WorthQueryApplicationRequestMutationDenial::ScopeResolution)?;
    let admission = selected
        .authorize_borrowed_operation(
            phase,
            &principal,
            &scope,
            binding.operation(),
            preconditions,
            request.scope,
        )
        .map_err(WorthQueryApplicationRequestMutationDenial::Authorization)?;
    Ok(AuthorizedMutation {
        principal_identity,
        admission,
    })
}

/// The identities of one request, encoded once by the entry point.
type Identities<'request, Schema, Intent> =
    ApplicationMutationIdentities<'request, Schema, IntentBinding<Schema, Intent>>;

type Request<'a, 'p, 's, 'k, Schema, Intent, SourcePreparation> =
    WorthQueryApplicationMutationRequestWithIdempotency<
        'a,
        'p,
        's,
        'k,
        Schema,
        Intent,
        SourcePreparation,
    >;

pub(in crate::application_entry) fn prepare<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &Request<'_, '_, '_, '_, Schema, Intent, SourcePreparation>,
    identities: &Identities<'_, Schema, Intent>,
    staged: WorthQueryStagedMutation<Schema, Intent>,
) -> Result<PreparedMutation<Schema, IntentBinding<Schema, Intent>>, WorthQueryApplicationRequestMutationDenial>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    let authorized = authorize(
        phase,
        &request.request,
        request
            .borrowed_preconditions
            .unwrap_or(&staged.preconditions),
    )?;
    prepare_authorized(phase, request, identities, staged.source, authorized)
}

pub(in crate::application_entry) fn prepare_selected<Schema, Intent, SourcePreparation>(
    phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    request: &Request<'_, '_, '_, '_, Schema, Intent, SourcePreparation>,
    identities: &Identities<'_, Schema, Intent>,
    staged: WorthQueryStagedMutation<Schema, Intent>,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
) -> Result<PreparedMutation<Schema, IntentBinding<Schema, Intent>>, WorthQueryApplicationRequestMutationDenial>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    prepare_selected_with_admission(phase, request, identities, staged, selected, None)
}

pub(in crate::application_entry::mutation) fn prepare_selected_with_admission<Schema, Intent, SourcePreparation>(
    phase: &AdvancementPhase<'_>,
    request: &Request<'_, '_, '_, '_, Schema, Intent, SourcePreparation>,
    identities: &Identities<'_, Schema, Intent>,
    staged: WorthQueryStagedMutation<Schema, Intent>,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    cache: Option<&WarmSessionAdmissionCache>,
) -> Result<PreparedMutation<Schema, IntentBinding<Schema, Intent>>, WorthQueryApplicationRequestMutationDenial>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <IntentBinding<Schema, Intent> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    let authorized = authorize_selected(
        phase,
        &request.request,
        request
            .borrowed_preconditions
            .unwrap_or(&staged.preconditions),
        selected,
        cache,
    )?;
    prepare_authorized(phase, request, identities, staged.source, authorized)
}
