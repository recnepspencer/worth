//! Explicit cold reconstruction; no ordinary query silently invokes this lane.
use super::{purpose, ProviderExecutionDenial as Denial};
use crate::domain_computation::{
    primary_graph::{
        application_query::{
            managed_index::{
                retention::{ManagedIndexState, ReadyIndex, ReadyIndexMaterial},
                source_acquisition,
            },
            WorthQueryObservedScopeSelector,
        },
        source_facts::SourceFactsAllocation,
        WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySelectedProductOperation,
    },
    provider_session::WorthQueryManagedGraphWorkSession,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;

#[allow(clippy::too_many_arguments)]
pub fn rebuild<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    state: &Arc<ManagedIndexState<S, I>>,
    parent: &WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    selected: &WorthQuerySelectedProductOperation<'_, S>,
    selector: &WorthQueryObservedScopeSelector,
    external: &WorthQueryAuthenticatedExternalPrincipal<S>,
    request: &WorthQueryRequestScope,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<(), Denial> {
    let epoch = state
        .begin_build(execution, selected)
        .map_err(Denial::Lifecycle)?;
    rebuild_claimed(
        execution,
        application,
        state,
        parent,
        selected,
        selector,
        external,
        request,
        allocation,
        epoch,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn rebuild_claimed<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    state: &Arc<ManagedIndexState<S, I>>,
    parent: &WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    selected: &WorthQuerySelectedProductOperation<'_, S>,
    selector: &WorthQueryObservedScopeSelector,
    external: &WorthQueryAuthenticatedExternalPrincipal<S>,
    request: &WorthQueryRequestScope,
    allocation: &Arc<SourceFactsAllocation>,
    epoch: u64,
) -> Result<(), Denial> {
    let result = (|| {
        let source_allocation = SourceFactsAllocation::open(execution)?;
        let source = source_acquisition::acquire(
            execution,
            application,
            state.adapter.as_ref(),
            parent,
            &state.association,
            selected,
            selector,
            external,
            request,
            source_allocation,
        )
        .map_err(Denial::Acquisition)?;
        let session = purpose::start(
            execution,
            application,
            parent,
            request,
            &state.association,
            Arc::clone(&source.terminal),
            allocation,
        )?;
        let build_identity = session.identity();
        if let Some(loan) = &source.rebuild_loan {
            return super::maintained_build::rebuild(
                execution,
                application,
                state,
                parent,
                selected,
                request,
                epoch,
                &source,
                loan,
                session,
            );
        }
        let (nodes, callback) = session
            .call(|actual| {
                state.adapter.build(
                    actual,
                    build_identity,
                    source.view(application.installed_schema().value_bindings()),
                    None,
                )
            })
            .map_err(Denial::Session)?
            .map_err(Denial::Work)?;
        let proof = session.complete(callback).map_err(Denial::Session)?;
        state
            .admit_build(epoch, &proof, parent, request, &source.terminal)
            .map_err(Denial::Lifecycle)?;
        let material = ReadyIndexMaterial::retain(execution, Arc::clone(&source.material), nodes)
            .map_err(Denial::Lifecycle)?;
        let root_allocation = SourceFactsAllocation::open(execution)?;
        super::super::super::one_shot::outcome::material::MaterialCompletion::new(
            execution,
            &root_allocation,
        )
        .arc::<ReadyIndex<S, I>>()?;
        let payload: Arc<dyn std::any::Any + Send + Sync> = material;
        let graph = application
            .primary_graph()
            .ok_or(Denial::ForeignAssociation)?;
        let cache = graph
            .with_runtime(execution, |runtime| {
                runtime.read_truth().retain_public_managed_index_cache(
                    execution,
                    selected
                        .request_basis()
                        .application_basis()
                        .snapshot_handle(),
                    &payload,
                )
            })
            .map_err(Denial::NativeSource)?;
        let installed = (|| {
            let root = ReadyIndex::retain(execution, source, cache.clone(), root_allocation)
                .map_err(Denial::Lifecycle)?;
            state
                .finish_build(epoch, root, &proof, parent, request)
                .map_err(Denial::Lifecycle)
        })();
        if installed.is_err() {
            drop(cache.retire());
        }
        installed
    })();
    if result.is_err() {
        state.failed(epoch);
    }
    result
}
