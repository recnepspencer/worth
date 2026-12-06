//! Scoped readiness can install only a private audience image.
use super::*;
use crate::domain_computation::primary_graph::application_query::{
    managed_index::maintained_read, output_source_observation::SourceQueryReaderAccess,
    ApplicationQueryNativeAccess,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub(super) fn ensure_audience_index_ready<
        B: ApplicationQueryBinding<S>,
        I: ApplicationManagedIndexBinding<S>,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: &mut BoundPlan<'_, S, B>,
        allocation: &Arc<SourceFactsAllocation>,
    ) -> Result<WorthQueryManagedIndex<S, I>, ReceiverCause> {
        context::with_maintained_read(
            execution,
            self,
            binding,
            plan,
            allocation,
            |plan, context| {
                let audience = context
                    .audience
                    .as_ref()
                    .ok_or(ReceiverCause::Refused(Refusal::ForeignContext))?;
                let security = context
                    .maintained_read_security()
                    .ok_or(ReceiverCause::Refused(Refusal::UnsupportedMode))?;
                let adapter = self
                    .managed_indexes
                    .get_admitted::<I>(execution, allocation)?
                    .ok_or(ReceiverCause::Refused(Refusal::MissingProvider))?;
                let candidate = ManagedIndexState::new(
                    execution,
                    context.association.clone(),
                    adapter,
                    &plan.graph_work,
                    &context.selected,
                )
                .map_err(lifecycle)?;
                let graph = self.primary_provider.graph_ref();
                let registry = crate::domain_computation::primary_graph::retain_managed_views(
                    graph.managed_derived_views(),
                )
                .ok_or(ReceiverCause::Refused(Refusal::ForeignContext))?;
                let state = match registry.find_index(execution, &candidate) {
                    Ok(state) => state,
                    Err(WorthQueryManagedIndexLifecycleDenial::NotReady) => candidate,
                    Err(cause) => return Err(lifecycle(cause)),
                };
                let shared = context
                    .selected
                    .retain_selection(execution)?
                    .prepare_shared_query_basis()
                    .map_err(|(_, cause)| {
                        ReceiverCause::Provider(ProviderExecutionDenial::NativeAdmission(cause))
                    })?;
                let access = SourceQueryReaderAccess::ordinary(
                    self,
                    &shared,
                    external,
                    plan.controls.request_scope(),
                )
                .with_head_security(Some(security));
                let image = maintained_read::audience::prepare(
                    execution,
                    &access,
                    &plan.graph_work,
                    &state,
                    &context.selector,
                    allocation,
                    audience,
                    &mut ApplicationQueryNativeAccess::acquire(),
                )
                .map_err(ReceiverCause::Provider)?;
                context.recheck_current(self)?;
                let (id, state) = registry
                    .register_index(execution, state)
                    .map_err(lifecycle)?;
                state.attach_audience(image).map_err(lifecycle)?;
                Ok(WorthQueryManagedIndex {
                    id,
                    state,
                    registry: Arc::downgrade(&registry),
                })
            },
        )
    }
}

fn lifecycle(cause: WorthQueryManagedIndexLifecycleDenial) -> ReceiverCause {
    ReceiverCause::Provider(ProviderExecutionDenial::Lifecycle(cause))
}
