//! Data-only field entries qualified to one immutable Native applied image.
//! A selected C generation remains the seed; no generation is issued at D.
use super::{field_delta, request_payment, root_view::IndexRootView};
use crate::contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::contracts::execution::request_stage::checkpoint;
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::indexes::data::definition::{DerivedIndexGenerationId, DerivedIndexId};
use crate::contracts::indexes::data::entry_map::DerivedIndexEntryMap;
use crate::contracts::indexes::data::maintenance::{
    DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    DerivedIndexMaintenanceDenialKind as Denial,
};
use crate::contracts::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey;
use crate::contracts::transactions::data::primitives::RecordRef;
use std::sync::{Arc, Mutex};
use worth_execution::{
    ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest,
};
use worth_foundational::facade::AspectFieldLocator;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::indexes::data::DerivedIndexGeneration;

type Entries = DerivedIndexEntryMap<AuthoritativeFieldComparisonKey, EntityId>;
/// A certified-empty selected index seeds from no generation.
type Key = (DerivedIndexId, Option<DerivedIndexGenerationId>);

#[derive(Debug)]
pub(crate) struct AppliedFieldEntries {
    pub(crate) entries: Entries,
    _seed: Option<Arc<DerivedIndexGeneration>>,
    _memory: ExecutionMemoryReservation,
}

#[derive(Debug)]
pub struct AppliedFieldImage {
    before: Arc<RelationalBranchRoot>,
    after: Arc<RelationalBranchRoot>,
    version: VersionId,
    changed_entities: Vec<EntityId>,
    changed_relations: Vec<RelationId>,
    previous: Option<Arc<Self>>,
    cache: Mutex<(u64, ExecutionOrderedMap<Key, Arc<AppliedFieldEntries>>)>,
    _memory: ExecutionMemoryReservation,
}
impl AppliedFieldImage {
    pub fn capture(
        execution: &ExecutionRequest<'_, '_>,
        before: Arc<RelationalBranchRoot>,
        after: Arc<RelationalBranchRoot>,
        version: VersionId,
        records: &[RecordRef],
        previous: Option<Arc<Self>>,
    ) -> Result<Arc<Self>, Cause> {
        let entities = execution
            .run_native_with_checkpoint(|context| {
                checkpoint(
                    context,
                    (records.len() as u64).saturating_mul(2).saturating_add(1),
                )?;
                Ok::<_, worth_execution::MapKernelStop>(
                    records
                        .iter()
                        .filter(|record| matches!(record, RecordRef::Entity(_)))
                        .count(),
                )
            })
            .map_err(Cause::from)?
            .0
            .map_err(Cause::from)?;
        let relations = records.len() - entities;
        let bytes = entities
            .checked_mul(std::mem::size_of::<EntityId>())
            .and_then(|bytes| {
                bytes.checked_add(relations.checked_mul(std::mem::size_of::<RelationId>())?)
            })
            .and_then(|bytes| {
                bytes.checked_add(
                    worth_foundational::allocation_layout::arc_bytes::<Self>()
                        .expect("sized Arc layout"),
                )
            })
            .ok_or(Cause::ChargedBytesOverflow)?;
        let memory = ExecutionMemoryReservation::reserve_in_scope(
            crate::contracts::execution::request_custody::request_lease(execution),
            bytes as u64,
        )
        .map_err(crate::contracts::execution::denial::lease_denial)?;
        let mut changed_entities = Vec::new();
        changed_entities
            .try_reserve_exact(entities)
            .map_err(|_| Cause::AllocationFailed)?;
        let mut changed_relations = Vec::new();
        changed_relations
            .try_reserve_exact(relations)
            .map_err(|_| Cause::AllocationFailed)?;
        for record in records {
            match record {
                RecordRef::Entity(id) => changed_entities.push(*id),
                RecordRef::Relation(id) => changed_relations.push(*id),
            }
        }
        Ok(Arc::new(Self {
            before,
            after,
            version,
            changed_entities,
            changed_relations,
            previous,
            cache: Mutex::new((0, ExecutionOrderedMap::default())),
            _memory: memory,
        }))
    }

    /// Newest image first. All records are observed at the reader's final
    /// applied root, including records supplied by an earlier revision.
    pub fn changed_records(
        &self,
    ) -> impl Iterator<Item = impl Iterator<Item = RecordRef> + '_> + '_ {
        std::iter::successors(Some(self), |image| image.previous.as_deref()).map(|image| {
            image
                .changed_entities
                .iter()
                .copied()
                .map(RecordRef::Entity)
                .chain(
                    image
                        .changed_relations
                        .iter()
                        .copied()
                        .map(RecordRef::Relation),
                )
        })
    }

    pub(crate) fn entries(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        key: Key,
        locator: &AspectFieldLocator,
        kind_scope: Option<crate::contracts::identity::data::primitives::KindId>,
        seed: Option<&Arc<DerivedIndexGeneration>>,
    ) -> Result<Arc<AppliedFieldEntries>, DerivedIndexMaintenanceDenial> {
        let budget = DerivedIndexMaintenanceBudget {
            maximum_work_units: None,
            maximum_cold_record_slots: Some(0),
            maximum_derived_rows: None,
        };
        let (prepared, counts) = request_payment::run(execution, budget, |work| {
            let mut path = Vec::new();
            let mut cursor = self;
            let mut entries;
            loop {
                let cache = cursor
                    .cache
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .1
                    .clone();
                work.lookup(cache.len(), 1)?;
                let cached = cache.get(&key).cloned();
                if let Some(cached) = cached {
                    if path.is_empty() {
                        return Ok(Err(cached));
                    }
                    entries = cached.entries.clone();
                    break;
                }
                work.grow_vec(&mut path)?;
                path.push(cursor);
                match cursor.previous.as_deref() {
                    Some(previous) => cursor = previous,
                    None => {
                        entries = match seed.map(|seed| &seed.entries) {
                            None => {
                                // A new map allocates its root before any edit.
                                super::persistent_allocation::prepare_empty_map::<
                                    AuthoritativeFieldComparisonKey,
                                    EntityId,
                                >(work)?;
                                Entries::default()
                            }
                            Some(worth_relational_branch::internal_port::indexes::data::DerivedIndexEntries::EntityField(selected)) => {
                                selected.clone()
                            }
                            Some(_) => return Err(Denial::GenerationKindMismatch(key.0)),
                        };
                        break;
                    }
                }
            }
            for image in path.into_iter().rev() {
                let before = image.previous.as_ref().map_or_else(
                    || IndexRootView::new(Arc::clone(&image.before)),
                    |prior| IndexRootView::applied(Arc::clone(&prior.after), prior.version),
                );
                let after = IndexRootView::applied(Arc::clone(&image.after), image.version);
                field_delta::entity(
                    execution,
                    &mut entries,
                    locator,
                    &before,
                    &after,
                    &image.changed_entities,
                    kind_scope,
                    work,
                )?;
            }
            work.prepare(
                1,
                (worth_foundational::allocation_layout::arc_bytes::<AppliedFieldEntries>()
                    .expect("sized Arc layout")) as u64,
            )?;
            Ok(Ok(entries))
        })?;
        let (result, memory) = prepared.into_funded_parts();
        match result {
            Err(cached) => Ok(cached),
            Ok(entries) => {
                // Publication of an immutable accelerator only. Never hold this
                // lock while reading Native rows or consulting request control.
                let value = Arc::new(AppliedFieldEntries {
                    entries,
                    _seed: seed.cloned(),
                    _memory: memory,
                });
                // Persistent snapshots let allocation and request checks run
                // before map access, without any cache lock being held.
                loop {
                    crate::contracts::execution::request_custody::check_request(execution)
                        .map_err(|cause| DerivedIndexMaintenanceDenial {
                            kind: Denial::Execution(cause),
                            work: counts,
                        })?;
                    let (epoch, mut entries) = self
                        .cache
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .clone();
                    execution
                        .run_native_with_checkpoint(|context| {
                            checkpoint(
                                context,
                                u64::from(usize::BITS - entries.len().max(1).leading_zeros()) * 11
                                    + 1,
                            )
                        })
                        .map_err(Cause::from)
                        .and_then(|result| result.0.map_err(Cause::from))
                        .map_err(|cause| DerivedIndexMaintenanceDenial {
                            kind: Denial::Execution(cause),
                            work: counts,
                        })?;
                    if let Some(cached) = entries.get(&key) {
                        return Ok(Arc::clone(cached));
                    }
                    entries
                        .insert_cloned_native_for_request(&key, &value, *execution)
                        .map_err(|cause| {
                            let cause = match cause {
                                ExecutionOrderedMapDenial::Request(cause) => cause.into(),
                                ExecutionOrderedMapDenial::CapacityOverflow => {
                                    Cause::ChargedBytesOverflow
                                }
                                ExecutionOrderedMapDenial::Allocation(cause) => match cause
                                    .classify()
                                {
                                    worth_execution::ExecutionAllocationDenialClass::Request(
                                        cause,
                                    ) => cause.into(),
                                    worth_execution::ExecutionAllocationDenialClass::Physical(
                                        _,
                                    ) => Cause::AllocationFailed,
                                },
                            };
                            DerivedIndexMaintenanceDenial {
                                kind: Denial::Execution(cause),
                                work: counts,
                            }
                        })?;
                    let next = epoch.checked_add(1).ok_or(DerivedIndexMaintenanceDenial {
                        kind: Denial::Execution(Cause::WorkCounterOverflow),
                        work: counts,
                    })?;
                    let mut cache = self
                        .cache
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    if cache.0 == epoch {
                        *cache = (next, entries);
                        return Ok(value);
                    }
                }
            }
        }
    }
}
