//! Select physical input before a provider can build or rank candidates.
use super::*;
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;
use worth_relational::facade::{
    identity::EntityId,
    runtime::{ManagedIndexSourceProgram, RelationalRuntime},
    snapshots::SnapshotHandle,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn observe_material<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    program: &ManagedIndexSourceProgram,
    scope: EntityId,
    owner: WorthQueryGraphWorkSessionIdentity,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    maximum: usize,
    audience: Option<&RowAudience>,
) -> Result<(IndexSource<ManagedIndexSourceObservation>, WorthQueryObservedGraphReadWork), Denial> {
    if let Some(audience) = audience {
        // The request-local build depends only on admitted inverse membership.
        // Adding a hidden row cannot move the request from shared reuse to a
        // fallible provider build.
        let (rows, work) = runtime
            .read_truth()
            .read_managed_index_scope(execution, snapshot, program, scope, |loan| {
                PersistentSourceRows::acquire_audience(
                    execution,
                    &loan,
                    owner,
                    adapter.installed().source_read().query().read_graph(),
                    maximum,
                    audience,
                )
            })
            .map_err(Denial::NativeSource)?
            .map_err(|cause| Denial::NativeSource(cause.into_native()))?;
        return Ok((IndexSource::Audience(rows), work));
    }
    let (observation, work) = checkpoint::observe(
        execution, runtime, snapshot, program, scope, owner, adapter, bindings,
    )?;
    let root = ManagedSourceRoot::<S, I>::from_payload(observation.payload().as_ref())
        .ok_or(Denial::ForeignAssociation)?;
    if root.rows.len() > maximum {
        return Err(Denial::NativeSource(
            ManagedIndexSourcePreparationDenial::Source(
                worth_relational::facade::runtime::DerivedRelationReadDenial::Definition(
                    worth_relational::facade::schema::DerivedRelationDenial::WorkBudgetExceeded,
                ),
            ),
        ));
    }
    Ok((IndexSource::Shared(observation), work))
}
