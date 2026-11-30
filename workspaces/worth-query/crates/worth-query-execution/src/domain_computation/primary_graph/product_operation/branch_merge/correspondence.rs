//! Which record of one branch is which record of another.
//!
//! A record keeps its identity on every branch that inherits it and on every
//! branch a merge carries it to, so identity corresponds first. Two records
//! correspond by a declared unique key only where no merge base holds either,
//! so each side created its own, and only where the whole canonical key is
//! equal.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_foundational::Sha256Digest;
use worth_merge_algebra::reconciler::{corresponding_key, KeyedCandidate};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    BoundedEntityFieldLookupRequest, BoundedIndexParityMode, DerivedIndexId,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState};
use super::regions::TouchedRecords;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;

/// Source identities whose record the target holds under another identity. It
/// pairs each identity at most once.
#[derive(Debug, Default)]
pub(super) struct Correspondence {
    target_of: BTreeMap<EntityId, EntityId>,
    source_of: BTreeMap<EntityId, EntityId>,
    ambiguous: BTreeSet<EntityId>,
}

impl Correspondence {
    /// The target's identity of a source record.
    pub(super) fn in_target(&self, source: EntityId) -> EntityId {
        self.target_of.get(&source).copied().unwrap_or(source)
    }

    /// The source's identity of a target record.
    pub(super) fn in_source(&self, target: EntityId) -> EntityId {
        self.source_of.get(&target).copied().unwrap_or(target)
    }

    /// Whether this record's unique keys are those of several records of the
    /// other side, so it is none of them.
    pub(super) fn is_ambiguous(&self, record: EntityId) -> bool {
        self.ambiguous.contains(&record)
    }

    /// Pair each record whose keys name one record of the other side, where
    /// that record's keys name it alone.
    fn pairing(twins: BTreeSet<(EntityId, EntityId)>) -> Self {
        let (mut of_target, mut of_source) = (BTreeMap::new(), BTreeMap::new());
        for (target, source) in &twins {
            *of_target.entry(*target).or_insert(0_usize) += 1;
            *of_source.entry(*source).or_insert(0_usize) += 1;
        }
        let mut found = Self::default();
        for (target, source) in twins {
            match (of_target[&target], of_source[&source]) {
                (1, 1) => {
                    found.target_of.insert(source, target);
                    found.source_of.insert(target, source);
                }
                (targets, sources) => {
                    let several = [(target, targets), (source, sources)];
                    let several = several.into_iter().filter(|(_, twins)| *twins > 1);
                    found.ambiguous.extend(several.map(|(record, _)| record));
                }
            }
        }
        found
    }
}

/// One head's records and the index that finds them by key.
pub(super) struct KeyedHead<'a> {
    pub(super) records: &'a CommitRecords<'a>,
    pub(super) basis: &'a AdmittedRelationalBranchBasis,
}

pub(super) struct KeyLookup<'a> {
    pub(super) graph: &'a WorthQueryPrimaryGraphIntegrationHandle,
    pub(super) runtime: &'a RelationalRuntime,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    pub(super) layout: &'a WorthQueryPrimaryGraphLayout,
}

impl KeyLookup<'_> {
    /// Pair every touched record one head was born with and the other was not
    /// with the other's record of the same unique key.
    ///
    /// Complexity: O(touched records), one index probe for each of their keys.
    pub(super) fn correspond(
        &self,
        target: &KeyedHead<'_>,
        source: &KeyedHead<'_>,
        bases: &[Rc<CommitRecords<'_>>],
        touched: &TouchedRecords,
    ) -> Result<Correspondence, Denial> {
        let mut twins = BTreeSet::new();
        for id in &touched.entities {
            let (on_target, on_source) = (target.records.entity(*id)?, source.records.entity(*id)?);
            match (on_target, on_source) {
                (None, Some(held)) => {
                    let found = self.twins(&held, target, source, bases)?;
                    twins.extend(found.into_iter().map(|twin| (twin, *id)));
                }
                (Some(held), None) => {
                    let found = self.twins(&held, source, target, bases)?;
                    twins.extend(found.into_iter().map(|twin| (*id, twin)));
                }
                _ => {}
            }
        }
        Ok(Correspondence::pairing(twins))
    }

    /// The records `other` was born with under one of `held`'s keys.
    fn twins(
        &self,
        held: &EntityState,
        other: &KeyedHead<'_>,
        own: &KeyedHead<'_>,
        bases: &[Rc<CommitRecords<'_>>],
    ) -> Result<Vec<EntityId>, Denial> {
        let mut found = Vec::new();
        if inherited(bases, held.id)? {
            return Ok(found);
        }
        for (locator, index) in self.layout.unique_columns(held.kind) {
            let Some(field) = FieldRef::of(locator) else {
                continue;
            };
            let Some(index) = index else {
                continue;
            };
            let Some(value) = held.fields.get(&field) else {
                continue;
            };
            if let Some(twin) = self.keyed(other, held, (locator, index, &field), value)?
                && own.records.entity(twin)?.is_none()
                && !inherited(bases, twin)?
            {
                found.push(twin);
            }
        }
        Ok(found)
    }

    /// The record `other` holds whose `field` is exactly `value`.
    fn keyed(
        &self,
        other: &KeyedHead<'_>,
        held: &EntityState,
        (locator, index, field): (&AspectFieldLocator, DerivedIndexId, &FieldRef),
        value: &AspectValue,
    ) -> Result<Option<EntityId>, Denial> {
        if matches!(value, AspectValue::Null) {
            return Ok(None);
        }
        self.graph
            .carry_primary_index_basis_for_basis(self.execution, self.runtime, other.basis)
            .map_err(|_| Denial::RecordUnreadable)?;
        let snapshot = open_exact_basis_snapshot(self.runtime, other.basis)
            .map_err(|_| Denial::HistoryUnavailable)?;
        let looked_up = BoundedEntityFieldLookupRequest::new(
            snapshot.clone(),
            index,
            held.kind,
            locator.clone(),
            value.clone(),
            2,
        )
        .map_err(|_| Denial::RecordUnreadable)
        .and_then(|request| {
            self.runtime
                .index_access()
                .execute_bounded_entity_field_lookup(
                    request,
                    BoundedIndexParityMode::Production,
                    self.execution,
                )
                .map_err(|_| Denial::RecordUnreadable)
        });
        crate::relational_snapshot_release::release_query_snapshot(self.runtime, &snapshot);
        let mut bucket = Vec::new();
        let mut identities = Vec::new();
        for id in looked_up?.candidate_entity_ids() {
            let candidate = other.records.entity(*id)?;
            if let Some(value) = candidate.as_ref().and_then(|held| held.fields.get(field)) {
                let key = canonical_aspect_value_bytes(value);
                bucket.push(KeyedCandidate {
                    digest: digest(&key),
                    key,
                });
                identities.push(*id);
            }
        }
        let key = canonical_aspect_value_bytes(value);
        Ok(corresponding_key(&digest(&key), &key, &bucket).map(|found| identities[found]))
    }
}

/// Whether a base holds the record, so neither side created it.
fn inherited(bases: &[Rc<CommitRecords<'_>>], id: EntityId) -> Result<bool, Denial> {
    for base in bases {
        if base.entity(id)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn digest(key: &[u8]) -> Vec<u8> {
    let mut digest = Sha256Digest::default();
    digest.update(b"worth.merge-correspondence.v1\0");
    digest.update(key);
    digest.finish().to_vec()
}
