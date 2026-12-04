//! Disclose one original subject under the target's current query authority.
use super::{WorthQuerySelectedCorrectionSource, WorthQuerySelectedProductOperation};
use std::{any::TypeId, num::NonZeroUsize};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_aftermath::{
        ApplicationCorrectionBinding, ApplicationCorrectionDerivationDenial,
        ApplicationInverseBinding, DeclaredCorrectionBinding,
    },
    application_query::{
        ApplicationQueryBinding, ApplicationQueryScopeBinding, ApplicationQueryScopeResolutionMode,
    },
    application_schema::{ApplicationScalarValueBinding, ApplicationSchema},
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryApplicationQueryAccessContext, WorthQueryApplicationQueryControls,
        WorthQueryPrincipalResolutionMode,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

#[derive(Debug)]
/// A source-disclosure, semantic-comparison or inverse-derivation refusal.
/// Current principal, execution and resource causes remain typed in their original owner.
pub enum WorthQueryCorrectionDerivationDenial {
    DurableStateAdmission(crate::domain_computation::execution_runtime::product_world::WorthQueryDurableStateAdmissionDenial),
    Idempotency(crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolutionDenial),
    Material(crate::facade::correction_material::QueryCorrectionMaterialDenial),
    ForeignPhase,
    ForeignSelection,
    TargetIncarnationChanged,
    UnsupportedSourceMeaning,
    SourceAlreadyReversed,
    Selection(Box<super::WorthQueryCorrectionSelectionDenial>),
    History(
        worth_query_execution_attempt::facade::aftermath_read_denial::WorthQueryAftermathCausalityReadDenial,
    ),
    OriginalSubjectChanged,
    SubjectNotDisclosed,
    MissingPreImage,
    SourceOutput(super::material::WorthQueryCorrectionOutputProjectionDenial),
    SemanticMaterialUnavailable,
    OriginalInputDecode(
        worth_query_declaration::facade::application_operation::ApplicationRetainedInputDenial,
    ),
    MissingTargetParent,
    InputCapture(crate::domain_computation::primary_graph::WorthQueryOperationInputCaptureDenial),
    CommandKey(worth_query_declaration::facade::application_schema::ApplicationValueEncodeDenial),
    SourceDiverged,
    RestoredSupport(super::WorthQueryCorrectionRestoredSupportDenial),
    UnsupportedTargetProgram,
    ProgramComparison(
        Box<worth_query_installation::facade::WorthQueryProgramAdoptionRequirementsDenial>,
    ),
    ProgramMeaningChanged(
        Box<worth_query_installation::facade::WorthQueryProgramAdoptionRequirements>,
    ),
    Action(worth_query_installation::facade::WorthQueryActionResolutionDenial),
    RequiredOutputReconciliation,
    Workflow(crate::domain_computation::primary_graph::WorthQueryApplicationAttemptDenial),
    TargetProgram(
        worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial,
    ),
    Basis(worth_relational::facade::snapshots::RelationalSnapshotAdmissionDenial),
    DependencyComparison(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial),
    Ancestry(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::ProductBranchAncestorSelectionDenial,
        >,
    ),
    Product(crate::basis::WorthQueryProductBranchAdmissionDenial),
    Principal(crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionDenial),
    Scope(crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial),
    Admission(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial),
    Read(crate::domain_computation::primary_graph::WorthQueryApplicationOneShotDenial),
    Domain(ApplicationCorrectionDerivationDenial),
}

type Disclosure<Schema, C> = <C as ApplicationCorrectionBinding<Schema>>::Disclosure;

#[expect(
    clippy::disallowed_methods,
    reason = "Type identity and names serve point lookup or diagnostics; canonical order uses declared identity"
)]
pub(super) fn disclose_correction_source<Schema, C>(
    target: &WorthQuerySelectedProductOperation<'_, Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request: &WorthQueryRequestScope,
    source: &WorthQuerySelectedCorrectionSource<'_, Schema>,
    maximum_history: Option<NonZeroUsize>,
    maximum_results: NonZeroUsize,
) -> Result<
    worth_runtime_world::facade::ProductBranchAncestorSelection,
    WorthQueryCorrectionDerivationDenial,
>
where
    Schema: ApplicationSchema,
    C: ApplicationCorrectionBinding<Schema>,
{
    use WorthQueryCorrectionDerivationDenial as Denial;
    let application = target.application();
    if !std::ptr::eq(application, source.application()) {
        return Err(Denial::ForeignSelection);
    }
    if target.product().observation().lifecycle_incarnation()
        != source.ancestry().target().lifecycle_incarnation()
    {
        return Err(Denial::TargetIncarnationChanged);
    }
    let execution = phase
        .execution_request_for(application.inner.runtime.product_runtime_ref())
        .map_err(|_| Denial::ForeignPhase)?;
    let ancestry = application
        .inner
        .runtime
        .product_runtime_ref()
        .owner_ref()
        .observation_port()
        .select_retained_product_branch_ancestor(
            &execution,
            target.product().observation(),
            source.ancestry().source().identity(),
            maximum_history,
        )
        .map_err(Denial::Ancestry)?;
    if source.occurrence().home_material().is_some() {
        application
            .inner
            .runtime
            .primary_provider_ref()
            .observe_correction_material(
                source.occurrence().commit_reference(),
                source.occurrence().member(),
            )
            .map_err(Denial::Material)?;
    }
    let disclosure = source
        .occurrence()
        .disclosure()
        .ok_or(Denial::UnsupportedSourceMeaning)?;
    let association = disclosure.association();
    let original_program = source
        .occurrence()
        .original_program()
        .ok_or(Denial::UnsupportedSourceMeaning)?;
    if !original_program.declares_binding(association.source_type()) {
        return Err(Denial::UnsupportedSourceMeaning);
    }
    if association.source_type() != TypeId::of::<C::Source>()
        || association.inverse_type() != TypeId::of::<ApplicationInverseBinding<Schema, C>>()
        || association.disclosure_query_type()
            != TypeId::of::<<Disclosure<Schema, C> as ApplicationQueryBinding<Schema>>::Query>()
        || DeclaredCorrectionBinding::of::<Schema, C>().as_ref() != Ok(association.declaration())
    {
        return Err(Denial::UnsupportedSourceMeaning);
    }
    let installed = application
        .installed_schema()
        .installed_query_binding::<Disclosure<Schema, C>>()
        .map_err(|_| Denial::UnsupportedSourceMeaning)?;
    if installed.query().identity() != disclosure.query() {
        return Err(Denial::UnsupportedSourceMeaning);
    }
    let principal = target
        .inner
        .resolve_authenticated_principal_admitted(
            &execution,
            installed.principal_binding(),
            principal,
            request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .map_err(Denial::Principal)?;
    let selector = source
        .occurrence()
        .scope()
        .ok_or(Denial::UnsupportedSourceMeaning)?;
    if <<Disclosure<Schema, C> as ApplicationQueryBinding<Schema>>::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::RESOLUTION_MODE
        == ApplicationQueryScopeResolutionMode::PrincipalIdentity
    {
        let identity = <Disclosure<Schema, C> as ApplicationQueryBinding<Schema>>::PrincipalIdentityBinding::encode(principal.principal_identity())
            .map_err(|_| Denial::OriginalSubjectChanged)?;
        if &identity != selector.value() { return Err(Denial::OriginalSubjectChanged); }
    }
    let scope = target
        .inner
        .resolve_retained_query_scope(
            &execution,
            Disclosure::<Schema, C>::scope_field(),
            selector,
            request,
        )
        .map_err(Denial::Scope)?;
    if scope.entity_id() != selector.subject() {
        return Err(Denial::OriginalSubjectChanged);
    }
    let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
    let selected = target
        .retain_selection(&execution)
        .map_err(Denial::Product)?;
    let (_, product, basis) = selected.into_parts();
    let controls = WorthQueryApplicationQueryControls::product_one_shot(
        product,
        basis,
        maximum_results,
        request,
    );
    let plan = application
        .inner
        .admit_correction_disclosure(
            &execution,
            installed.query(),
            &access,
            disclosure.parameters(),
            controls,
        )
        .map_err(Denial::Admission)?;
    if !application
        .inner
        .execute_correction_disclosure(&execution, plan, selector.subject())
        .map_err(Denial::Read)?
    {
        return Err(Denial::SubjectNotDisclosed);
    }
    Ok(ancestry)
}
#[cfg(test)]
#[path = "disclosure_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
