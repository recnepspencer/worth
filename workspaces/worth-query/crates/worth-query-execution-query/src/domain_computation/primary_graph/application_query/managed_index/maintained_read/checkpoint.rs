//! Readmit derived index material after the caller has authorized its Source.
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::{
    identity::EntityId,
    runtime::{
        ManagedIndexCheckpointLoad, ManagedIndexSourceObservation,
        ManagedIndexSourcePreparationDenial, ManagedIndexSourceProgram, RelationalRuntime,
    },
    snapshots::SnapshotHandle,
};

use super::super::source::{
    occurrences::{MaterialDenial, PersistentSourceRows},
    service::retain_root,
};
use super::{Denial, InstalledIndexProvider, WorthQueryObservedGraphReadWork};
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;

pub(super) fn observe<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    handle: &SnapshotHandle,
    program: &ManagedIndexSourceProgram,
    scope: EntityId,
    owner: WorthQueryGraphWorkSessionIdentity,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
) -> Result<
    (
        ManagedIndexSourceObservation,
        WorthQueryObservedGraphReadWork,
    ),
    Denial,
> {
    let reader = runtime.read_truth();
    if let Some(root) = reader
        .observe_managed_index_source_if_ready(execution, handle, program, scope)
        .map_err(Denial::NativeSource)?
    {
        return Ok((root, no_source_io()));
    }
    if !adapter.is_checkpointed() {
        return Err(Denial::NativeSource(
            ManagedIndexSourcePreparationDenial::RootUnavailable,
        ));
    }
    let checkpoint = reader
        .managed_index_checkpoint(execution, handle, program, scope)
        .map_err(Denial::NativeSource)?;
    if matches!(checkpoint, ManagedIndexCheckpointLoad::Missing) {
        return Err(Denial::NativeSource(
            ManagedIndexSourcePreparationDenial::RootUnavailable,
        ));
    }
    let loan = reader
        .prepare_managed_index_rebuild(execution, handle, program, scope)
        .map_err(Denial::NativeSource)?;
    let read = adapter.installed().source_read();
    let graph = read.query().read_graph();
    let maximum = read.limits().maximum_results().get().min(
        std::num::NonZeroUsize::new(graph.maximum_result_count())
            .map_or(usize::MAX, std::num::NonZeroUsize::get),
    );
    let decoded = checkpoint
        .artifact()
        .and_then(|artifact| adapter.readmit_checkpoint(artifact));
    let inline = match &checkpoint {
        ManagedIndexCheckpointLoad::Present(admitted) if decoded.is_some() => {
            PersistentSourceRows::readmit_inline_rows(
                execution, &loan, admitted, owner, graph, maximum,
            )
            .map_err(|cause| Denial::NativeSource(cause.into_native()))?
        }
        _ => None,
    };
    let (rows, observed) = if let Some(rows) = inline {
        (rows, no_source_io())
    } else {
        PersistentSourceRows::acquire_with_work(
            execution,
            &loan.rows(*execution),
            owner,
            graph,
            maximum,
        )
        .map_err(|cause| Denial::NativeSource(MaterialDenial::into_native(cause)))?
    };
    let nodes = adapter
        .build(execution, owner, rows.view(bindings, None), decoded)
        .map_err(Denial::Work)?;
    let root = retain_root(
        execution,
        Arc::clone(adapter),
        bindings.clone(),
        rows,
        nodes,
    )
    .map_err(Denial::NativeSource)?;
    let (observation, retirement) = reader
        .finish_managed_index_rebuild(execution, handle, &loan, &root)
        .map_err(Denial::NativeSource)?;
    drop(retirement);
    Ok((observation, observed))
}

pub(super) fn no_source_io() -> WorthQueryObservedGraphReadWork {
    WorthQueryObservedGraphReadWork {
        examined_candidates: 0,
        projected_records: 0,
        projected_fields: 0,
        relation_records_examined: 0,
        ordering_comparisons: 0,
    }
}
