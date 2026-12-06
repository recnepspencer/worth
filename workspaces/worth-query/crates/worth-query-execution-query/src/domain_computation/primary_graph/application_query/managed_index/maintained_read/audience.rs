//! Prepare and reuse only the Source material admitted for this Parent.
use super::*;
use crate::domain_computation::primary_graph::application_query::managed_index::retention::{
    audience::AudienceIndexImage, ManagedIndexState,
    WorthQueryManagedIndexLifecycleDenial as Lifecycle,
};
use crate::domain_computation::primary_graph::retain_managed_views;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

pub(in crate::domain_computation::primary_graph::application_query::managed_index) fn find_ready<
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    association: &WorthQueryInstalledManagedIndexParent,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    audience: &RowAudience,
) -> Result<Option<Arc<AudienceIndexImage>>, Denial> {
    let selected = access.shared.selected();
    let candidate = ManagedIndexState::new(
        execution,
        association.clone(),
        Arc::clone(adapter),
        parent,
        selected,
    )
    .map_err(Denial::Lifecycle)?;
    let graph = access.application.primary_provider.graph_ref();
    let registry =
        retain_managed_views(graph.managed_derived_views()).ok_or(Denial::ForeignAssociation)?;
    let state = match registry.find_index(execution, &candidate) {
        Ok(state) => state,
        Err(Lifecycle::NotReady) => return Ok(None),
        Err(cause) => return Err(Denial::Lifecycle(cause)),
    };
    let truth = selected
        .request_basis()
        .application_basis()
        .snapshot_handle();
    Ok(state.audience_image(truth, audience))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::domain_computation::primary_graph::application_query::managed_index) fn prepare<
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    state: &ManagedIndexState<S, I>,
    selector: &WorthQueryObservedScopeSelector,
    allocation: &Arc<SourceFactsAllocation>,
    audience: &RowAudience,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<Arc<AudienceIndexImage>, Denial> {
    let truth = access
        .shared
        .selected()
        .request_basis()
        .application_basis()
        .snapshot_handle();
    if let Some(image) = state.audience_image(truth, audience) {
        return Ok(image);
    }
    let (_, material, _) = read_source(
        execution,
        access,
        parent,
        &state.association,
        selector,
        &state.adapter,
        allocation,
        Some(DisclosedSourceInput {
            audience,
            ready: None,
        }),
        native,
    )?;
    let IndexSource::Audience(rows) = material else {
        return Err(Denial::ForeignAssociation);
    };
    let bindings = access.application.installed_schema().value_bindings();
    let nodes = state
        .adapter
        .build(execution, rows.owner(), rows.view(bindings, None), None)
        .map_err(Denial::Work)?;
    Ok(AudienceIndexImage::retain(
        execution, allocation, rows, nodes, truth, audience,
    )?)
}
