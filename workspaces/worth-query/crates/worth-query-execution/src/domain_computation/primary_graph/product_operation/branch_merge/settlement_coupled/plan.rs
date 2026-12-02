//! Selecting which declared coupled outputs belong to a staged settlement commit.
use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CreateIntent, EntityMutationIntent, MutationIntent, WorkerIntentBatch,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::disclosure::Projection;
use super::super::emergency_elevation::ElevationKinds;
use super::super::outcome::WorthQueryMergePreview;
use super::super::policies::FieldRef;
use super::super::records::CommitRecords;
use super::super::subject_reach::reach_column;
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::families::WorthQuerySettlementCoupledFamily;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// One declared output demand scheduled into the settlement's composite commit.
pub(super) struct PlannedCoupledOutput {
    pub(super) family_idx: usize,
    pub(super) family: &'static str,
    pub(super) source: EntityId,
    pub(super) key: AspectValue,
}

/// Pre-extracted deleted/updated/created key fields from a staged batch.
pub(in super::super) struct BatchKeyOverlay {
    deleted: BTreeSet<EntityId>,
    updated: FieldOverlay,
    created: FieldOverlay,
}

impl BatchKeyOverlay {
    pub(in super::super) fn from_batch(batch: Option<&WorkerIntentBatch>) -> Self {
        let (deleted, updated, created) = inspect_batch(batch);
        Self {
            deleted,
            updated,
            created,
        }
    }
}

/// Select the declared outputs to couple into a settlement commit whose staged
/// body writes `sources` (ascending, deduplicated):
/// 1. Every retained output on `target` whose source entity is in `sources`
///    (and is not deleted by `batch`).
/// 2. Every output in `preview.derived_outputs()` whose source entity is in
///    `sources` (and is not deleted by `batch`).
///
/// Preserves declared family order and deduplicates by `(family_idx, source)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn select_coupled_outputs<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    target: &ProductBranchObservation,
    overlay: &BatchKeyOverlay,
    preview: &WorthQueryMergePreview,
    sources: &[EntityId],
    families: &[WorthQuerySettlementCoupledFamily],
) -> Result<Vec<PlannedCoupledOutput>, Denial> {
    if sources.is_empty() || families.is_empty() {
        return Ok(Vec::new());
    }
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let layout = graph.layout_ref();
    let keys: Vec<(KindId, FieldRef)> = families
        .iter()
        .map(|entry| reach_column(&layout, entry.family().key()))
        .collect::<Result<Vec<_>, _>>()?;

    let BatchKeyOverlay {
        deleted,
        updated: updated_fields,
        created: created_fields,
    } = overlay;
    let elevation = ElevationKinds::installed(application);
    let records = CommitRecords::open(
        runtime,
        execution,
        &Projection::Whole,
        &elevation,
        target.basis().relational_basis(),
    )?;

    let authority = application.inner.runtime.authority_identity().as_u64();
    let schema = application.inner.installed_schema.binding_identity();
    let occurrence = target.lifecycle_incarnation();
    let generation = target.reference_generation().get();

    let mut planned = Vec::new();
    let mut seen = BTreeSet::new();
    for (family_idx, entry) in families.iter().enumerate() {
        let family_name = entry.family().name();
        let (kind, key_field) = &keys[family_idx];

        // 1. Retained outputs on `target` whose source entity is written by the settlement.
        let retained_sources = {
            let lineage = graph
                .output_lineage_ref()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut retained = Vec::new();
            for scope in lineage
                .family_scopes(execution, family_name)
                .map_err(|_| Denial::HistoryUnavailable)?
            {
                let source = EntityId::new(
                    PartitionId(scope.partition_id()),
                    scope.local_slot(),
                    scope.generation(),
                );
                if deleted.contains(&source) || sources.binary_search(&source).is_err() {
                    continue;
                }
                let current = lineage
                    .resolve_current_family(
                        execution,
                        authority,
                        &schema,
                        scope,
                        family_name,
                        occurrence,
                        generation,
                    )
                    .map_err(|_| Denial::HistoryUnavailable)?;
                if !current.candidates.is_empty() {
                    retained.push(source);
                }
            }
            retained
        };

        for source in retained_sources {
            let key = resolve_source_key(
                source,
                *kind,
                key_field,
                &updated_fields,
                &created_fields,
                &records,
            )?;
            if let Some(key) = key
                && seen.insert((family_idx, source))
            {
                planned.push(PlannedCoupledOutput {
                    family_idx,
                    family: family_name,
                    source,
                    key,
                });
            }
        }

        // 2. Outputs either side derived since the merge base whose source is in `sources`.
        for derived in preview.derived_outputs() {
            if derived.family() != family_name {
                continue;
            }
            let source = derived.source();
            if deleted.contains(&source) || sources.binary_search(&source).is_err() {
                continue;
            }
            let key = match derived.key() {
                Some(key) => Some(key.clone()),
                None => resolve_source_key(
                    source,
                    *kind,
                    key_field,
                    &updated_fields,
                    &created_fields,
                    &records,
                )?,
            };
            if let Some(key) = key
                && seen.insert((family_idx, source))
            {
                planned.push(PlannedCoupledOutput {
                    family_idx,
                    family: family_name,
                    source,
                    key,
                });
            }
        }
    }
    Ok(planned)
}

type FieldOverlay = BTreeMap<EntityId, BTreeMap<FieldRef, AspectValue>>;

fn inspect_batch(
    batch: Option<&WorkerIntentBatch>,
) -> (BTreeSet<EntityId>, FieldOverlay, FieldOverlay) {
    let mut deleted = BTreeSet::new();
    let mut updated = FieldOverlay::new();
    let mut created = FieldOverlay::new();
    let Some(batch) = batch else {
        return (deleted, updated, created);
    };
    for intent in &batch.intents {
        match intent {
            MutationIntent::Entity(EntityMutationIntent::Delete(delete)) => {
                deleted.insert(delete.entity_id);
            }
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(update)) => {
                let entry = updated.entry(update.entity_id).or_default();
                for (locator, value) in update.fields.field_sets.iter() {
                    if let Some(field) = FieldRef::of(locator) {
                        entry.insert(field, value.clone());
                    }
                }
            }
            MutationIntent::Create(CreateIntent::Entity(spec)) => {
                if let Some(worth_relational::facade::transactions::RecordRef::Entity(id)) =
                    spec.client_key.carried_record()
                {
                    let entry = created.entry(id).or_default();
                    for (locator, value) in spec.fields.iter() {
                        if let Some(field) = FieldRef::of(locator) {
                            entry.insert(field, value.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (deleted, updated, created)
}

fn resolve_source_key(
    source: EntityId,
    kind: KindId,
    key_field: &FieldRef,
    updated: &FieldOverlay,
    created: &FieldOverlay,
    records: &CommitRecords<'_>,
) -> Result<Option<AspectValue>, Denial> {
    if let Some(value) = updated
        .get(&source)
        .and_then(|fields| fields.get(key_field))
    {
        return Ok(Some(value.clone()));
    }
    if let Some(value) = created
        .get(&source)
        .and_then(|fields| fields.get(key_field))
    {
        return Ok(Some(value.clone()));
    }
    let held = records.entity(source)?.filter(|held| held.kind == kind);
    Ok(held.and_then(|held| held.fields.get(key_field).cloned()))
}
