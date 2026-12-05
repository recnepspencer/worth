//! Build the key projection once per exact field basis and use ordered seeks
//! for pages and batch membership. Field bindings define the key order.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::domain_computation::authorization::subject_reach_cache::ScopeKeyIndex;

use worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryGraph;
use worth_query_execution_lineage::facade::domain_computation::primary_graph::invariant_projection::read_basis::{
    CapturedReadFootprint, ReadFootprintRecorder,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::authorization::RelationalAuthorizationObservationDenial;
use worth_relational::facade::runtime::{ProjectionAspectRequirement, ProjectionAspectScope, RelationalRuntime};
use worth_relational::facade::storage::RecordLifecycleState;

use super::reach::GovernedReach;

use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::eligibility::prepared::foreign_runtime;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;

#[derive(Default)]
pub(super) struct ReachableKeys {
    index: Option<Arc<ScopeKeyIndex>>,
    pub(super) reused_cache: bool,
}

impl ReachableKeys {
    fn keys(&self) -> &[AspectValue] {
        self.index.as_deref().map_or(&[], ScopeKeyIndex::keys)
    }

    pub(super) fn len(&self) -> usize {
        self.keys().len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.keys().is_empty()
    }

    /// O(log N) decoded comparisons per candidate.
    pub(super) fn contains<Field>(&self, candidate: &Field::Value) -> bool
    where
        Field: RecordSelection,
        Field::Value: Ord,
    {
        self.keys()
            .binary_search_by(|raw| decode::<Field>(raw).cmp(candidate))
            .is_ok()
    }

    /// O(log N + K) decoded keys and O(K) result storage.
    pub(super) fn page<Field>(
        &self,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> (Vec<Field::Value>, bool)
    where
        Field: RecordSelection,
        Field::Value: Ord,
    {
        let keys = self.keys();
        let start = after.map_or(0, |cursor| {
            keys.partition_point(|raw| &decode::<Field>(raw) <= cursor)
        });
        let remaining = &keys[start..];
        let window = &remaining[..remaining.len().min(width.get())];
        (
            window.iter().map(decode::<Field>).collect(),
            remaining.len() > window.len(),
        )
    }
}

fn decode<Field: RecordSelection>(raw: &AspectValue) -> Field::Value {
    <Field::Binding as ApplicationReadableScalarValueBinding>::decode(raw)
        .expect("index keys passed this exact field binding's decoder at construction")
}

/// Cold fill at the selected snapshot. Read only the governed reach set
/// and order distinct keys by the application's comparator once.
fn build_scope_key_index<Schema, Field>(
    (graph, relational): (&WorthQueryPrimaryGraph, &RelationalRuntime),
    execution: &ExecutionRequest<'_, '_>,
    selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    field: Field,
    aspect: &str,
    request: &WorthQueryRequestScope,
    reach: &GovernedReach,
) -> Result<
    Option<(Vec<AspectValue>, Option<CapturedReadFootprint>)>,
    WorthQueryOperationAuthorizationDenial,
>
where
    Schema: ApplicationSchema,
    Field: RecordSelection,
    Field::Value: Ord,
{
    let Some(locator) = graph
        .layout_ref()
        .field_locator(field.entity(), aspect, field.field())
    else {
        return Ok(None);
    };
    let [field_key] = locator.field_path().fields() else {
        return Ok(None);
    };
    let snapshot = selected
        .request_basis()
        .application_basis()
        .snapshot_handle();
    let aspect_key = locator.aspect().aspect_key().clone();
    let projection =
        ProjectionAspectScope::from_requirements([ProjectionAspectRequirement::fields(
            aspect_key.clone(),
            [field_key.clone()],
        )]);
    let view = relational
        .read_truth()
        .project_snapshot(snapshot)
        .ok_or_else(|| foreign_runtime(field.entity()))?;
    let recorder = ReadFootprintRecorder::default();
    let mut keys = BTreeMap::new();
    for &entity in reach.base.iter() {
        admit_request(request, field.field())?;
        if !reach.allows_scope(entity) {
            continue;
        }
        recorder.field(entity, locator);
        let key = view
            .entity_record_with_projection_scope(execution, entity, projection.clone(), |record| {
                if record.lifecycle() != RecordLifecycleState::Live {
                    return None;
                }
                let raw = record
                    .observe_aspect_field(&aspect_key, field_key)?
                    .value()?;
                let key =
                    <Field::Binding as ApplicationReadableScalarValueBinding>::decode(raw).ok()?;
                Some((key, raw.clone()))
            })
            .map_err(|cause| {
                WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                    field.field(),
                    RelationalAuthorizationObservationDenial::Execution(cause),
                )
            })?;
        if let Some((key, raw)) = key {
            keys.entry(key).or_insert(raw);
        }
    }
    Ok(Some((keys.into_values().collect(), recorder.finish())))
}

mod coordination;
