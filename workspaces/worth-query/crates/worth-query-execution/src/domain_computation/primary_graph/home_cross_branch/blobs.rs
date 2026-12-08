//! Reachability readmitted from exact installed branch heads during collection.
use super::{installed_heads, WorthQueryPrimaryGraphApplicationRuntime};
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, ContractValidatedAspectValueView};
use worth_query_declaration::facade::{
    application_schema::{
        ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding, ApplicationSchema,
    },
    blobs::BlobFieldBinding,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_installation::facade::ApplicationFieldBindingOwnerKind;
use worth_relational::facade::{identity::KindId, storage::RecordLifecycleState};
use worth_runtime_world::facade::{BlobCollection, BlobStageDenial};

/// Enumerates the live references under the owner's collection barrier.
/// Scans use the request's work envelope and the caller's remaining row budget.
/// No deletion can proceed from a partial or unreadable head cut.
#[doc(hidden)]
pub fn collect_live_blob_refs<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    _collection: &BlobCollection,
    mut budget: usize,
) -> Result<BTreeMap<[u8; 32], usize>, BlobStageDenial> {
    let heads =
        installed_heads(application, execution).map_err(|_| BlobStageDenial::Unavailable)?;
    let handle = application
        .inner
        .retain_primary_graph_integration_handle()
        .ok_or(BlobStageDenial::Unavailable)?;
    handle.with_query_runtime(execution, |runtime, layout| {
        let mut fields = BTreeMap::<KindId, Vec<AspectFieldLocator>>::new();
        for binding in application.installed_schema().value_bindings().bindings() {
            if binding.identity() != &BlobFieldBinding::IDENTITY {
                continue;
            }
            let locus = binding.locus();
            if locus.owner_kind() != ApplicationFieldBindingOwnerKind::Entity {
                return Err(BlobStageDenial::Unavailable);
            }
            let field = layout
                .field(locus.entity(), locus.aspect(), locus.field())
                .ok_or(BlobStageDenial::Unavailable)?;
            fields
                .entry(field.entity_kind)
                .or_default()
                .push(field.locator.clone());
        }
        let mut selections = BTreeMap::new();
        for head in &heads {
            let (_, branches) = selections
                .entry(*head.selected_commit())
                .or_insert((head, 0_usize));
            *branches += 1;
        }
        let mut reachable = BTreeMap::new();
        for (head, branches) in selections.into_values() {
            let mut selected = BTreeSet::new();
            let view = runtime
                .read_truth()
                .project_observation(&head.basis().relational_basis().observation())
                .map_err(|_| BlobStageDenial::Unavailable)?;
            for (&kind, fields) in &fields {
                let read = view
                    .bounded_entities_of_kind(execution, kind, budget)
                    .map_err(|_| BlobStageDenial::Unavailable)?
                    .map_err(|_| BlobStageDenial::Unavailable)?;
                budget = budget.saturating_sub(read.work_units());
                for record in read
                    .records()
                    .iter()
                    .filter(|record| record.lifecycle == RecordLifecycleState::Live)
                {
                    let Some(state) = record.authoritative_aspect_state.as_ref() else {
                        continue;
                    };
                    for field in fields {
                        let Some(aspect) = state.get(field.aspect().aspect_key()) else {
                            continue;
                        };
                        let value = match aspect.view() {
                            ContractValidatedAspectValueView::Scalar(value) => Some(value),
                            ContractValidatedAspectValueView::Struct(values) => field
                                .field_path()
                                .fields()
                                .first()
                                .and_then(|key| values.get(key)),
                        };
                        if let Some(value) = value {
                            let blob = BlobFieldBinding::decode(value)
                                .map_err(|_| BlobStageDenial::Unavailable)?;
                            selected.insert(*BlobFieldBinding::stored_object(&blob));
                        }
                    }
                }
            }
            for object in selected {
                *reachable.entry(object).or_insert(0) += branches;
            }
        }
        Ok(reachable)
    })
}
