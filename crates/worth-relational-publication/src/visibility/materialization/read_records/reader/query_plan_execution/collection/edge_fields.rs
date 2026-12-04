//! Exact indexed relation-field membership and the source facts behind it.
use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::{AspectFieldLocator, RelationDirection};
use worth_relational_contracts::internal_port::{
    identity::data::{EntityId, KindId},
    indexes::data::definition::DerivedIndexId,
    storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey,
};

use super::{
    Cause, CollectionRead, QueryCollectionScope, QueryPlanDenial, QueryRelatedPolarity, RelationalPinnedRead, predicate,
    funding::{Funding, lookup_work},
    witness::tree_entry,
};
use crate::visibility::materialization::read_records::reader::pinned_read::relation_field_lookup::{
    RelationalRelationFieldLookup, RelationalRelationFieldMatches,
};

/// Owner-issued evidence for an edge-field equality search, including empty buckets.
#[derive(Debug)]
pub struct QueryRelationFieldWitness {
    index: DerivedIndexId,
    kind: KindId,
    locator: AspectFieldLocator,
    key: AuthoritativeFieldComparisonKey,
    direction: RelationDirection,
    anchors: BTreeSet<EntityId>,
    answer: RelationalRelationFieldMatches,
    _memory: Option<ExecutionMemoryReservation>,
}

impl QueryRelationFieldWitness {
    pub fn lookup(&self) -> RelationalRelationFieldLookup<'_> {
        RelationalRelationFieldLookup {
            index: self.index,
            kind: self.kind,
            locator: &self.locator,
            key: &self.key,
            direction: self.direction,
            anchors: &self.anchors,
        }
    }

    pub fn answer(&self) -> &RelationalRelationFieldMatches {
        &self.answer
    }
}

pub(super) struct EdgeFieldSelection {
    witnesses: Vec<QueryRelationFieldWitness>,
    matching: Vec<(BTreeSet<EntityId>, QueryRelatedPolarity)>,
    _scratch: Option<ExecutionMemoryReservation>,
}

impl EdgeFieldSelection {
    pub(super) fn prepare<Snapshot>(
        pin: &RelationalPinnedRead<Snapshot>,
        scope: &QueryCollectionScope<'_>,
        read: &mut CollectionRead<'_>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Self, QueryPlanDenial> {
        let count = scope.relation_fields.len();
        let mut scratch = funding
            .reserve(slice_bytes::<(BTreeSet<EntityId>, QueryRelatedPolarity)>(
                count,
            )?)?;
        let mut witnesses: Vec<QueryRelationFieldWitness> = Vec::new();
        let mut matching: Vec<(BTreeSet<EntityId>, QueryRelatedPolarity)> = Vec::new();
        witnesses
            .try_reserve_exact(count)
            .map_err(|_| Cause::AllocationFailed)?;
        matching
            .try_reserve_exact(count)
            .map_err(|_| Cause::AllocationFailed)?;

        for predicate in scope.relation_fields {
            let bytes = AuthoritativeFieldComparisonKey::required_encoded_capacity_bytes(
                predicate.expected,
            )
            .ok_or(Cause::ChargedBytesOverflow)?;
            let retained = bytes
                .checked_add(slice_bytes::<QueryRelationFieldWitness>(1)?)
                .and_then(|n| n.checked_add(predicate.locator.owned_retained_bytes() as u64))
                .ok_or(Cause::ChargedBytesOverflow)?;
            let mut memory = funding.reserve(retained)?;
            funding.work(1 + bytes / 64)?;
            let key = AuthoritativeFieldComparisonKey::from_aspect_value(predicate.expected);

            let mut anchors = BTreeSet::new();
            if let Some((prior, (matched, polarity))) = witnesses.last().zip(matching.last()) {
                for &entity in &prior.anchors {
                    funding.work(lookup_work(matched.len()))?;
                    if matched.contains(&entity) == (*polarity == QueryRelatedPolarity::Exists) {
                        insert(&mut anchors, entity, funding, &mut memory)?;
                    }
                }
            } else {
                for &entity in scope.candidates {
                    insert(&mut anchors, entity, funding, &mut memory)?;
                }
            }
            let lookup = RelationalRelationFieldLookup {
                index: predicate.index,
                kind: predicate.relation_kind,
                locator: predicate.locator,
                key: &key,
                direction: predicate.direction,
                anchors: &anchors,
            };
            let answer = pin.lookup_relation_field_in_stage(
                funding.request,
                lookup,
                funding.context,
                &mut |units| {
                    if let Some(admit) = funding.admit.as_mut() {
                        admit(units as u64)?;
                    }
                    Ok(())
                },
            )?;
            let mut accepted = BTreeSet::new();
            let mut constants = None;
            let mut examined = BTreeMap::new();
            let has_target_predicate = !predicate::is_empty(&predicate.target);
            for matched in answer.matches() {
                funding.work(1)?;
                if matched.counterpart_kind != Some(predicate.target_kind) {
                    continue;
                }
                let (anchor, target) = match predicate.direction {
                    RelationDirection::Forward => {
                        (matched.relation.source, matched.relation.target)
                    }
                    RelationDirection::Reverse => {
                        (matched.relation.target, matched.relation.source)
                    }
                };
                if let Some(cap) = predicate.max_related {
                    funding.work(lookup_work(accepted.len()) + lookup_work(examined.len()))?;
                    if accepted.contains(&anchor) {
                        continue;
                    }
                    if !examined.contains_key(&anchor) {
                        funding.grow(&mut scratch, tree_entry::<(EntityId, u32)>())?;
                    }
                    let count = examined.entry(anchor).or_insert(0_u32);
                    if *count == cap.get() {
                        return Err(QueryPlanDenial::RelatedCandidateLimit);
                    }
                    *count += 1;
                }
                if has_target_predicate
                    && !read.matches(
                        target,
                        predicate.target_kind,
                        &predicate.target,
                        &mut constants,
                        funding,
                    )?
                {
                    continue;
                }
                insert(&mut accepted, anchor, funding, &mut scratch)?;
            }
            matching.push((accepted, predicate.polarity));
            witnesses.push(QueryRelationFieldWitness {
                index: predicate.index,
                kind: predicate.relation_kind,
                locator: predicate.locator.clone(),
                key,
                direction: predicate.direction,
                anchors,
                answer,
                _memory: memory,
            });
        }

        Ok(Self {
            witnesses,
            matching,
            _scratch: scratch,
        })
    }

    pub(super) fn accepts(
        &self,
        entity: EntityId,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        for (matching, polarity) in &self.matching {
            funding.work(lookup_work(matching.len()))?;
            if matching.contains(&entity) != (*polarity == QueryRelatedPolarity::Exists) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn into_witnesses(self) -> Vec<QueryRelationFieldWitness> {
        self.witnesses
    }
}

fn insert(
    entities: &mut BTreeSet<EntityId>,
    entity: EntityId,
    funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    memory: &mut Option<ExecutionMemoryReservation>,
) -> Result<(), QueryPlanDenial> {
    funding.work(2 * lookup_work(entities.len()))?;
    if !entities.contains(&entity) {
        funding.grow(memory, tree_entry::<EntityId>())?;
        entities.insert(entity);
    }
    Ok(())
}

fn slice_bytes<T>(count: usize) -> Result<u64, Cause> {
    count
        .checked_mul(size_of::<T>())
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(Cause::ChargedBytesOverflow)
}
