//! Which record of one branch is which record of another.
//!
//! A record keeps its identity on every branch that inherits it and on every
//! branch a merge carries it to, so identity corresponds first. Two records
//! born apart correspond only by a declared unique key, and only where the
//! whole canonical key is equal.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_foundational::Sha256Digest;
use worth_merge_algebra::reconciler::{corresponding_key, KeyedCandidate};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{BoundedEntityFieldLookupRequest, BoundedIndexParityMode};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState};
use super::regions::TouchedRecords;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;

/// Source identities whose record the target holds under another identity.
#[derive(Debug, Default)]
pub(super) struct Correspondence {
    target_of: BTreeMap<EntityId, EntityId>,
    source_of: BTreeMap<EntityId, EntityId>,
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

    fn pair(&mut self, target: EntityId, source: EntityId) {
        self.target_of.insert(source, target);
        self.source_of.insert(target, source);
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
    /// Pair every touched record one head holds and the other does not with
    /// the other's record of the same unique key.
    ///
    /// Complexity: O(touched records), one index probe for each such record.
    pub(super) fn correspond(
        &self,
        target: &KeyedHead<'_>,
        source: &KeyedHead<'_>,
        touched: &TouchedRecords,
    ) -> Result<Correspondence, Denial> {
        let mut found = Correspondence::default();
        for id in &touched.entities {
            let (on_target, on_source) = (target.records.entity(*id)?, source.records.entity(*id)?);
            match (on_target, on_source) {
                (None, Some(held)) => {
                    if let Some(twin) = self.twin(&held, target, source)? {
                        found.pair(twin, *id);
                    }
                }
                (Some(held), None) => {
                    if let Some(twin) = self.twin(&held, source, target)? {
                        found.pair(*id, twin);
                    }
                }
                _ => {}
            }
        }
        Ok(found)
    }

    /// The record `other` holds under `held`'s key, unless `own` holds it too
    /// and it is therefore another record.
    fn twin(
        &self,
        held: &EntityState,
        other: &KeyedHead<'_>,
        own: &KeyedHead<'_>,
    ) -> Result<Option<EntityId>, Denial> {
        for (locator, index) in self.layout.unique_columns(held.kind) {
            let Some(value) = FieldRef::of(locator).and_then(|field| held.fields.get(&field))
            else {
                continue;
            };
            let Some(index) = index else {
                continue;
            };
            let key = canonical_aspect_value_bytes(value);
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
            let candidates = looked_up?;
            let mut bucket = Vec::new();
            let mut states = Vec::new();
            for id in candidates.candidate_entity_ids() {
                let Some(candidate) = other.records.entity(*id)? else {
                    continue;
                };
                let field = FieldRef::of(locator).expect("the key read above has one field");
                if let Some(value) = candidate.fields.get(&field) {
                    let key = canonical_aspect_value_bytes(value);
                    bucket.push(KeyedCandidate {
                        digest: digest(&key),
                        key,
                    });
                    states.push(candidate.id);
                }
            }
            let twin = corresponding_key(&digest(&key), &key, &bucket).map(|index| states[index]);
            if let Some(twin) = twin
                && own.records.entity(twin)?.is_none()
            {
                return Ok(Some(twin));
            }
        }
        Ok(None)
    }
}

fn digest(key: &[u8]) -> Vec<u8> {
    let mut digest = Sha256Digest::default();
    digest.update(b"worth.merge-correspondence.v1\0");
    digest.update(key);
    digest.finish().to_vec()
}
