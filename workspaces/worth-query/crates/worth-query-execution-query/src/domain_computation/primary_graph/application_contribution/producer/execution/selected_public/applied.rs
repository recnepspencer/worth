//! Applied producer preparation reuses the selected conventional admission spine.
use super::*;
use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
pub fn prepare_applied_public_mutation<'selected, 'runtime, S, B>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    installed: &TypedInstalledProducer<S, B>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    current: &'selected SharedSelectedProductOperation<
        WorthQuerySelectedProductOperation<'runtime, S>,
    >,
    before: &worth_relational::facade::runtime::RelationalPinnedRead,
    candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    external: &WorthQueryAuthenticatedExternalPrincipal<S>,
    request: &WorthQueryRequestScope,
    input: &MutationInput<S, B>,
) -> Result<PreparedSelectedPublicMutation<'selected, 'runtime, S, B>, SelectedPublicPreparationStop>
where
    S: ApplicationSchema + 'static,
    B: WorthQueryApplicationProducerBinding<S>,
    MutationScope<S, B>: ApplicationEntityMarkerIdentity<S>,
{
    prepare_public_mutation(
        execution,
        installed,
        runtime,
        current,
        external,
        request,
        input,
        None,
        Some((before, candidate)),
    )
}
