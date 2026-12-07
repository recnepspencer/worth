//! Equality probes over the exact selected root and its carried RelationField generation.
use super::{branch, contracts, RelationalPinnedRead};
use branch::indexes::data::DerivedIndexEntries;
use branch::visibility::materialization::read_records::projection::{
    query_locus_projection::authoritative_state_query_locus_value, RelationalAdjacencyDirection,
    RelationalAdjacencyVisit, RelationalBorrowedRecordReadDenial, RelationalRelationMetadata,
    VisibilityProjectionView,
};
use contracts::{
    execution::{denial_cause::RelationalExecutionDenialCause as Cause, request_stage::checkpoint},
    identity::data::{EntityId, KindId, RelationId},
    indexes::data::definition::{DerivedIndexGenerationId, DerivedIndexId, DerivedIndexKind},
    storage::data::{
        authoritative_field_comparison_key::AuthoritativeFieldComparisonKey,
        read_records::RecordLifecycleState,
    },
};
use std::collections::BTreeSet;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelContext};
use worth_foundational::facade::{AspectFieldLocator, LocatorAuthority, RelationDirection};
use worth_relational_storage::internal_port::storage::data::RelationalFieldRevision;

pub struct RelationalRelationFieldLookup<'a> {
    pub index: DerivedIndexId,
    pub kind: KindId,
    pub locator: &'a AspectFieldLocator,
    pub key: &'a AuthoritativeFieldComparisonKey,
    pub direction: RelationDirection,
    pub anchors: &'a BTreeSet<EntityId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalRelationFieldMatch {
    pub relation: RelationalRelationMetadata,
    pub field_revision: RelationalFieldRevision,
    /// Kind of the live endpoint opposite the anchor, if one exists.
    pub counterpart_kind: Option<KindId>,
}

#[derive(Debug)]
pub struct RelationalRelationFieldMatches {
    matches: Vec<RelationalRelationFieldMatch>,
    generation: Option<DerivedIndexGenerationId>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl RelationalRelationFieldMatches {
    pub fn matches(&self) -> &[RelationalRelationFieldMatch] {
        &self.matches
    }
    pub fn generation(&self) -> Option<DerivedIndexGenerationId> {
        self.generation
    }
}

impl<Snapshot> RelationalPinnedRead<Snapshot> {
    /// Seek a single value bucket and verify its candidates at this exact root.
    /// A committed pin requires the exact index generation. An applied pin
    /// evaluates the same comparison key on its own selected adjacency.
    pub fn lookup_relation_field(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        scope: RelationalRelationFieldLookup<'_>,
        mut admit: impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<RelationalRelationFieldMatches, Cause> {
        let (answer, _) = execution
            .run_native_with_checkpoint(|context| {
                self.lookup_relation_field_in_stage(execution, scope, context, &mut admit)
            })
            .map_err(Cause::from)?;
        answer
    }

    pub(in crate::internal_port::visibility::materialization::read_records::reader) fn lookup_relation_field_in_stage(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        scope: RelationalRelationFieldLookup<'_>,
        context: &mut MapKernelContext<'_, '_>,
        admit: &mut impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<RelationalRelationFieldMatches, Cause> {
        admit(1)?;
        let generation = self.confirmed_relation_generation(&scope)?;
        let projection = self.project_read();
        let locator_bytes = u64::try_from(scope.locator.owned_retained_bytes())
            .map_err(|_| Cause::ChargedBytesOverflow)?;
        let _locator_memory = execution
            .reserve_retained_memory_in_stage(context, locator_bytes)
            .map_err(Cause::from)?;
        let revision_locator = AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            scope.locator.aspect().aspect_key().clone(),
            scope.locator.field_path().clone(),
        );
        let probe = RelationFieldProbe {
            projection: &projection,
            execution,
            revision_locator: &revision_locator,
            scope,
        };
        let answer = match generation {
            Some(generation) => probe.indexed(generation, context, admit),
            None => probe.projected(context, admit),
        }?;
        if answer.generation().is_some() {
            self.instrumentation.count_query_index_path();
        }
        Ok(answer)
    }

    fn confirmed_relation_generation(
        &self,
        scope: &RelationalRelationFieldLookup<'_>,
    ) -> Result<Option<&branch::indexes::data::SharedDerivedIndexGeneration>, Cause> {
        // The selected physical candidate includes edits and chain retractions.
        if self.applied_changes.is_some() {
            return Ok(None);
        }
        let selected = self
            .indexes
            .get(&scope.index)
            .ok_or(Cause::EquivalenceContractUnavailable)?;
        match &selected.definition.kind {
            DerivedIndexKind::RelationField { field_locator } if field_locator == scope.locator => {
                selected
                    .selection
                    .materialized()
                    .map(Some)
                    .ok_or(Cause::EquivalenceContractUnavailable)
            }
            _ => Err(Cause::EquivalenceContractUnavailable),
        }
    }
}

struct RelationFieldProbe<'a, 'r, 'e, 's> {
    projection: &'a VisibilityProjectionView,
    execution: &'r ExecutionRequest<'e, 's>,
    revision_locator: &'a AspectFieldLocator,
    scope: RelationalRelationFieldLookup<'a>,
}

impl RelationFieldProbe<'_, '_, '_, '_> {
    fn indexed(
        &self,
        generation: &branch::indexes::data::SharedDerivedIndexGeneration,
        context: &mut MapKernelContext<'_, '_>,
        admit: &mut impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<RelationalRelationFieldMatches, Cause> {
        let DerivedIndexEntries::RelationField(entries) = &generation.entries else {
            return Err(Cause::EquivalenceContractUnavailable);
        };
        checkpoint(
            context,
            1 + u64::from(usize::BITS - entries.len().leading_zeros()),
        )?;
        self.execution
            .record_read_work(worth_execution::ReadWorkKind::IndexEntry);
        let rows = entries.get(self.scope.key);
        let mut result = RelationalRelationFieldMatches::empty(
            self.execution,
            context,
            Some(generation.generation_id),
        )?;
        result.reserve(rows.map_or(0, |rows| rows.len()))?;
        for id in rows.into_iter().flat_map(|rows| rows.iter().copied()) {
            self.execution
                .record_read_work(worth_execution::ReadWorkKind::IndexEntry);
            admit(1)?;
            if let Some(found) = self.read(id, context)? {
                result.matches.push(found);
            }
        }
        Ok(result)
    }

    fn projected(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        admit: &mut impl FnMut(usize) -> Result<(), Cause>,
    ) -> Result<RelationalRelationFieldMatches, Cause> {
        let mut result = RelationalRelationFieldMatches::empty(self.execution, context, None)?;
        let direction = match self.scope.direction {
            RelationDirection::Forward => RelationalAdjacencyDirection::Outgoing,
            RelationDirection::Reverse => RelationalAdjacencyDirection::Incoming,
        };
        for &anchor in self.scope.anchors {
            let mut scratch = self
                .execution
                .reserve_retained_memory_in_stage(context, 0)
                .map_err(Cause::from)?;
            self.projection.try_visit_adjacency_ids(
                self.execution,
                anchor,
                self.scope.kind,
                direction,
                |event| {
                    match event {
                        RelationalAdjacencyVisit::Prepare { work, bytes } => {
                            checkpoint(context, work)?;
                            if let Some(memory) = scratch.as_mut() {
                                let held = memory
                                    .bytes()
                                    .checked_add(bytes)
                                    .ok_or(Cause::ChargedBytesOverflow)?;
                                memory.resize(held).map_err(memory_denial)?;
                            }
                        }
                        RelationalAdjacencyVisit::List => admit(1)?,
                        RelationalAdjacencyVisit::Acquired => {}
                        RelationalAdjacencyVisit::Relation(id) => {
                            admit(1)?;
                            if let Some(found) = self.read(id, context)? {
                                if result.matches.len() == result.matches.capacity() {
                                    let capacity = result
                                        .matches
                                        .len()
                                        .checked_mul(2)
                                        .ok_or(Cause::ChargedBytesOverflow)?
                                        .max(4);
                                    result.reserve(capacity)?;
                                }
                                result.matches.push(found);
                            }
                        }
                    }
                    Ok::<_, Cause>(())
                },
            )??;
        }
        let count = result.matches.len();
        let sort_work = (count as u64)
            .checked_mul(u64::from(usize::BITS - count.leading_zeros()))
            .ok_or(Cause::WorkCounterOverflow)?;
        checkpoint(context, sort_work)?;
        result
            .matches
            .sort_unstable_by_key(|found| found.relation.relation_id);
        result
            .matches
            .dedup_by_key(|found| found.relation.relation_id);
        Ok(result)
    }

    fn read(
        &self,
        id: RelationId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<RelationalRelationFieldMatch>, Cause> {
        let scope = &self.scope;
        checkpoint(
            context,
            self.projection
                .exact_relation_state_read_work_bound()
                .ok_or(Cause::EquivalenceContractUnavailable)?,
        )?;
        let relation = self
            .projection
            .read_exact_relation_state(self.execution, id, |relation, state| {
                if relation.kind_id != scope.kind
                    || relation.lifecycle != RecordLifecycleState::Live
                {
                    return Ok(None);
                }
                let anchor = match scope.direction {
                    RelationDirection::Forward => relation.source,
                    RelationDirection::Reverse => relation.target,
                };
                if !scope.anchors.contains(&anchor) {
                    return Ok(None);
                }
                let value = authoritative_state_query_locus_value(state, scope.locator);
                let Some(value) = value else {
                    return Ok(None);
                };
                let bytes = AuthoritativeFieldComparisonKey::required_encoded_capacity_bytes(value)
                    .ok_or(Cause::ChargedBytesOverflow)?;
                checkpoint(context, 1 + bytes / 64)?;
                let _key_memory = self
                    .execution
                    .reserve_retained_memory_in_stage(context, bytes)
                    .map_err(Cause::from)?;
                let key = AuthoritativeFieldComparisonKey::from_aspect_value(value);
                Ok::<_, Cause>((&key == scope.key).then_some(relation))
            })
            .map_err(borrowed)?
            .transpose()?
            .flatten();
        let Some(relation) = relation else {
            return Ok(None);
        };
        let field_revision = self
            .projection
            .relation_field_revision(self.execution, relation.relation_id, self.revision_locator)?
            .ok_or(Cause::EquivalenceContractUnavailable)?;
        Ok(Some(RelationalRelationFieldMatch {
            relation,
            field_revision,
            counterpart_kind: self.counterpart_kind(relation, context)?,
        }))
    }

    fn counterpart_kind(
        &self,
        relation: RelationalRelationMetadata,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<KindId>, Cause> {
        let endpoint = match self.scope.direction {
            RelationDirection::Forward => relation.target,
            RelationDirection::Reverse => relation.source,
        };
        checkpoint(
            context,
            self.projection
                .exact_entity_state_read_work_bound()
                .ok_or(Cause::EquivalenceContractUnavailable)?,
        )?;
        self.projection
            .read_exact_entity_state(self.execution, endpoint, |entity, _| entity.kind_id)
            .map_err(borrowed)
    }
}

impl RelationalRelationFieldMatches {
    fn empty(
        execution: &ExecutionRequest<'_, '_>,
        context: &MapKernelContext<'_, '_>,
        generation: Option<DerivedIndexGenerationId>,
    ) -> Result<Self, Cause> {
        Ok(Self {
            matches: Vec::new(),
            generation,
            _memory: execution
                .reserve_retained_memory_in_stage(context, 0)
                .map_err(Cause::from)?,
        })
    }

    fn reserve(&mut self, capacity: usize) -> Result<(), Cause> {
        let bytes = capacity
            .checked_mul(size_of::<RelationalRelationFieldMatch>())
            .and_then(|value| u64::try_from(value).ok())
            .ok_or(Cause::ChargedBytesOverflow)?;
        if let Some(memory) = self._memory.as_mut() {
            // Vec growth can coexist with its previous allocation during copying.
            let peak = bytes
                .checked_add(memory.bytes())
                .ok_or(Cause::ChargedBytesOverflow)?;
            memory.resize(peak).map_err(memory_denial)?;
        }
        self.matches
            .try_reserve_exact(capacity - self.matches.len())
            .map_err(|_| Cause::AllocationFailed)?;
        if let Some(memory) = self._memory.as_mut() {
            memory.resize(bytes).map_err(memory_denial)?;
        }
        Ok(())
    }
}

pub(super) fn borrowed(denial: RelationalBorrowedRecordReadDenial) -> Cause {
    match denial {
        RelationalBorrowedRecordReadDenial::Execution(cause) => cause,
        RelationalBorrowedRecordReadDenial::ExactBasisRequired => {
            Cause::EquivalenceContractUnavailable
        }
    }
}

pub(super) fn memory_denial(error: worth_execution::MemoryLimitDenial) -> Cause {
    contracts::execution::denial::lease_denial(worth_execution::LeaseDenial::MemoryExhausted(error))
}
