//! Shared post-authorization producer progression for ordinary and selected Fresh.

use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_for;
mod completion;
mod preparation;
use super::*;
pub use preparation::prepare_authorized;
use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

type MutationScope<Schema, Binding> = <<Operation<Schema, Binding> as ApplicationMutationBinding<
    Schema,
>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope;

#[allow(clippy::too_many_arguments)]
pub fn execute_authorized<Schema, Binding>(
    phase: &WorthQueryAdvancementPhase<'_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    shared: &crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
    external_principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request_scope: &WorthQueryRequestScope,
    principal: &crate::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal<
        Schema,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Principal,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
    >,
    original_scope: Option<
        &crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity<
            Schema,
            MutationScope<Schema, Binding>,
        >,
    >,
    admission: crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation<
        Schema,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Operation,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Input,
        MutationScope<Schema, Binding>,
    >,
    required_output: RequiredOutputDemandContext,
    provider: &std::sync::Arc<Binding::Provider>,
    source: SourceValue<Schema, Binding>,
    observed_source: crate::domain_computation::primary_graph::WorthQueryObservedSource<
        SourceQuery<Schema, Binding>,
    >,
    input: <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Input,
    matched_predecessors: Option<super::super::demand::MatchedRequiredPredecessors<'_>>,
    successor_of: Option<[u8; 32]>,
    commit_authority: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    edition: super::super::InstalledProducerEdition,
    producer_contacts: &mut usize,
) -> Result<ProducerExecutionOutcome, ProducerExecutionStop>
where
    Schema: ApplicationSchema + 'static,
    Binding: WorthQueryApplicationProducerBinding<Schema>,
    SourceValue<Schema, Binding>:
        crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
            Schema,
            SourceQuery<Schema, Binding>,
        >,
{
    let member_execution =
        execution_for(phase, &runtime.runtime.product_runtime).map_err(|_| {
            denial(
                WorthQueryOutputDemandDenialKind::ForeignSettlement,
                Binding::IDENTITY,
            )
        })?;
    let plan = prepare_authorized::<Schema, Binding>(
        phase,
        runtime,
        shared,
        external_principal,
        request_scope,
        principal,
        original_scope,
        admission,
        required_output,
        std::sync::Arc::clone(provider),
        source,
        observed_source,
        input,
        matched_predecessors,
        successor_of,
        commit_authority,
        edition,
        producer_contacts,
    )?;
    super::canonical_apply::run_one(plan, member_execution)
}
