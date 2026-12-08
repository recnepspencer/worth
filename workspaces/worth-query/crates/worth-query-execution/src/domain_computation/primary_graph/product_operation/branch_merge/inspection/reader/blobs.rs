//! A point lookup of one blob column through the installed disclosure scope.
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::{
    application_schema::{fragment::ColumnIdentity, ApplicationReadableScalarValueBinding},
    blobs::{BlobField, BlobFieldBinding},
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    indexes::{
        BoundedEntityFieldLookupDenialKind, BoundedEntityFieldSelectedLookup,
        BoundedIndexParityMode,
    },
    mvcc::CompanionPreflightStop,
    runtime::RelationalBorrowedRecordReadDenial,
};

use super::super::super::emergency_elevation::ElevationKinds;
use super::super::WorthQueryInspectedTarget;
use super::{naming, Denial, FieldRef, Reader, RecordLifecycleState, WorthQueryInspection};
use super::{
    ExecutionRequest, KindId, WorthQueryPrimaryGraphLayout, WorthQuerySelectedProductOperation,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

/// Selects one disclosed column with one installed unique-key lookup.
/// The host still has to ask every reach carried by the selected record.
pub fn inspect_blob_field<Schema: ApplicationSchema>(
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    execution: &ExecutionRequest<'_, '_>,
    inspection: &WorthQueryInspection,
    column: ColumnIdentity,
    key_column: ColumnIdentity,
    key: &AspectValue,
) -> Result<Option<(WorthQueryInspectedTarget, BlobField)>, Denial> {
    use crate::domain_computation::primary_graph::index_currency::{
        ensure_selected_field_indexes_admitted, SelectedFieldIndexAdmissionStop,
    };

    let application = selected.application();
    let graph = application.inner.primary_provider.graph_ref();
    let layout = graph.layout_ref();
    let Some((kind, field)) = disclosed_column(application, &layout, inspection, column) else {
        return Ok(None);
    };
    let Some(key_field) = layout
        .field(key_column.entity(), key_column.aspect(), key_column.field())
        .filter(|field| field.entity_kind == kind && field.unique)
    else {
        return Ok(None);
    };
    if key_column
        .installed(application.installed_schema().value_bindings().fragments())
        .is_err()
    {
        return Ok(None);
    }
    let Some(index) = key_field.equality_index_id else {
        return Ok(None);
    };
    let locator = &key_field.locator;
    let elevation = ElevationKinds::installed(application);
    let basis = selected.product().relational_basis();
    graph.with_runtime(execution, |runtime| {
        ensure_selected_field_indexes_admitted(execution, runtime, basis, &[index]).map_err(
            |stop| match stop {
                SelectedFieldIndexAdmissionStop::Admission(CompanionPreflightStop::Execution(
                    cause,
                )) => Denial::Read(cause),
                _ => Denial::RecordUnreadable,
            },
        )?;
        let view = runtime
            .read_truth()
            .project_observation(&basis.observation())
            .map_err(super::unprojected)?;
        let found = runtime
            .index_access()
            .execute_bounded_entity_field_lookup(
                BoundedEntityFieldSelectedLookup::new(&view, index, kind, locator, key, 2),
                BoundedIndexParityMode::Production,
                execution,
            )
            .map_err(|stop| match stop.kind() {
                BoundedEntityFieldLookupDenialKind::Execution(cause) => Denial::Read(cause),
                _ => Denial::RecordUnreadable,
            })?;
        let [id] = found.candidate_entity_ids() else {
            return Ok(None);
        };
        if found.overflowed() {
            return Ok(None);
        }
        Reader {
            view,
            execution,
            layout: &layout,
            inspection,
            elevation: &elevation,
        }
        .blob(kind, *id, &field)
    })
}

fn disclosed_column<Schema: ApplicationSchema>(
    application: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    layout: &WorthQueryPrimaryGraphLayout,
    inspection: &WorthQueryInspection,
    column: ColumnIdentity,
) -> Option<(KindId, FieldRef)> {
    column
        .installed(application.installed_schema().value_bindings().fragments())
        .ok()?;
    let installed = layout.field(column.entity(), column.aspect(), column.field())?;
    let kind = installed.entity_kind;
    let field = FieldRef::of(&installed.locator)?;
    (inspection.inspects(kind) && inspection.shown.shows_column(kind, &field))
        .then_some((kind, field))
}

impl Reader<'_, '_, '_> {
    fn blob(
        &self,
        kind: super::KindId,
        id: super::EntityId,
        column: &FieldRef,
    ) -> Result<Option<(WorthQueryInspectedTarget, BlobField)>, Denial> {
        self.view
            .read_exact_entity_state(self.execution, id, |metadata, state| {
                if metadata.lifecycle != RecordLifecycleState::Live || metadata.kind_id != kind {
                    return None;
                }
                let target = self.target(kind, id, state)?;
                let value = naming::held(state, column)?;
                Some((target, BlobFieldBinding::decode(&value).ok()?))
            })
            .map(Option::flatten)
            .map_err(|cause| match cause {
                RelationalBorrowedRecordReadDenial::ExactBasisRequired => Denial::RecordUnreadable,
                RelationalBorrowedRecordReadDenial::Execution(cause) => Denial::Read(cause),
            })
    }
}
