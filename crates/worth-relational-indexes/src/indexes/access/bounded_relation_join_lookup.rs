use crate::branch::indexes::data::bounded_relation_join_lookup::{
    BoundedRelationJoinLookupDenial, BoundedRelationJoinLookupDenialKind,
    BoundedRelationJoinLookupDenialOwnerPort as _, BoundedRelationJoinLookupOutcome,
    BoundedRelationJoinLookupOutcomeOwnerPort as _, BoundedRelationJoinLookupRequest,
    BoundedRelationJoinLookupWork,
};
use std::collections::BTreeSet;

use super::selected_index::{PinnedIndex, PinnedIndexLookup};
use crate::branch::indexes::data::bounded_entity_field_lookup::BoundedIndexParityMode;
use crate::branch::indexes::data::DerivedIndexEntries;
use crate::contracts::indexes::data::definition::DerivedIndexKind;
use crate::contracts::indexes::data::relation_join::{RelationJoinEntry, RelationJoinKey};

pub fn lookup(
    read: PinnedIndexLookup<'_>,
    request: BoundedRelationJoinLookupRequest,
    parity_mode: BoundedIndexParityMode,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BoundedRelationJoinLookupOutcome, BoundedRelationJoinLookupDenial> {
    crate::contracts::execution::request_custody::check_request(execution).map_err(|cause| {
        denial(
            BoundedRelationJoinLookupDenialKind::Execution(cause),
            &request,
        )
    })?;
    let projection = read.project_snapshot(request.snapshot()).ok_or_else(|| {
        denial(
            BoundedRelationJoinLookupDenialKind::SnapshotUnavailable,
            &request,
        )
    })?;
    let source = super::super::projected_field_values::IndexProjectionSource::exact(&projection)
        .ok_or_else(|| {
            denial(
                BoundedRelationJoinLookupDenialKind::SnapshotUnavailable,
                &request,
            )
        })?;
    let prepared = prepare_relation_join_lookup(read.selected_index(request.index_id()), &request)?;
    execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry);
    let indexed_entries = prepared.indexed_entries();
    let overflowed = indexed_entries.len() > request.candidate_limit();
    let examined_entry_count = indexed_entries.len().min(request.candidate_limit());
    let candidate_entity_ids = prepared.verification.verify_entries(
        execution,
        &source,
        &indexed_entries
            .iter()
            .take(examined_entry_count)
            .inspect(|_| execution.record_read_work(worth_execution::ReadWorkKind::IndexEntry))
            .copied()
            .collect::<Vec<_>>(),
    )?;
    let outcome = BoundedRelationJoinLookupOutcome::new(
        prepared.generation_id,
        candidate_entity_ids,
        BoundedRelationJoinLookupWork::for_verified_candidates(examined_entry_count),
        overflowed,
        parity_mode,
    );
    super::selected_index::certify_parity(parity_mode, read.instrumentation, || {
        certify_storage_parity(
            execution,
            &source,
            &prepared.verification,
            &request,
            &outcome,
        )
    })?;
    read.instrumentation.count_query_index_path();
    Ok(outcome)
}

/// The generation this lookup is pinned to, carried by shared ownership so the
/// entries stay readable without retaining the index subsystem lock.
struct PreparedRelationJoinLookup {
    generation_id: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    generation: std::sync::Arc<crate::branch::indexes::data::DerivedIndexGeneration>,
    key: RelationJoinKey,
    verification: RelationJoinVerification,
}

impl PreparedRelationJoinLookup {
    fn indexed_entries(
        &self,
    ) -> crate::contracts::indexes::data::entry_map::DerivedIndexRows<RelationJoinEntry> {
        let DerivedIndexEntries::RelationJoin(entries) = &self.generation.entries else {
            return Default::default();
        };
        entries.get(&self.key).cloned().unwrap_or_default()
    }
}

fn prepare_relation_join_lookup(
    selected: Option<&PinnedIndex>,
    request: &BoundedRelationJoinLookupRequest,
) -> Result<PreparedRelationJoinLookup, BoundedRelationJoinLookupDenial> {
    let selected = selected.ok_or_else(|| {
        denial(
            BoundedRelationJoinLookupDenialKind::IndexNotInstalled,
            request,
        )
    })?;
    let verification = RelationJoinVerification::new(&selected.definition, request)?;
    let generation = super::selected_index::admit_pinned_generation(Some(selected), || {
        denial(
            BoundedRelationJoinLookupDenialKind::ExactGenerationUnavailable,
            request,
        )
    })?
    .to_arc();
    if !matches!(generation.entries, DerivedIndexEntries::RelationJoin(_)) {
        return Err(denial(
            BoundedRelationJoinLookupDenialKind::WrongIndexKind,
            request,
        ));
    }
    Ok(PreparedRelationJoinLookup {
        generation_id: generation.generation_id,
        key: RelationJoinKey::new(request.left_entity_id(), request.right_entity_id()),
        generation,
        verification,
    })
}

struct RelationJoinVerification {
    join: crate::contracts::indexes::data::relation_join::RelationJoinDefinition,
    left_entity_id: crate::contracts::identity::data::record_ids::EntityId,
    right_entity_id: crate::contracts::identity::data::record_ids::EntityId,
    index_id: crate::contracts::indexes::data::definition::DerivedIndexId,
}

impl RelationJoinVerification {
    fn new(
        definition: &crate::contracts::indexes::data::definition::DerivedIndexDefinition,
        request: &BoundedRelationJoinLookupRequest,
    ) -> Result<Self, BoundedRelationJoinLookupDenial> {
        let DerivedIndexKind::RelationJoin(join) = definition.kind else {
            return Err(corrupt(request));
        };
        Ok(Self {
            join,
            left_entity_id: request.left_entity_id(),
            right_entity_id: request.right_entity_id(),
            index_id: request.index_id(),
        })
    }

    fn verify_external_endpoints(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &super::super::projected_field_values::IndexProjectionSource<'_>,
    ) -> Result<(), BoundedRelationJoinLookupDenial> {
        let left = source
            .with_entity(execution, self.left_entity_id, Clone::clone)
            .map_err(|cause| {
                BoundedRelationJoinLookupDenial::new(
                    BoundedRelationJoinLookupDenialKind::Execution(cause),
                    self.index_id,
                )
            })?
            .ok_or_else(|| self.corrupt())?;
        let right = source
            .with_entity(execution, self.right_entity_id, Clone::clone)
            .map_err(|cause| {
                BoundedRelationJoinLookupDenial::new(
                    BoundedRelationJoinLookupDenialKind::Execution(cause),
                    self.index_id,
                )
            })?
            .ok_or_else(|| self.corrupt())?;
        if left.kind.kind_id == self.join.left().external_entity_kind()
            && right.kind.kind_id == self.join.right().external_entity_kind()
        {
            Ok(())
        } else {
            Err(self.corrupt())
        }
    }

    fn verify_entries(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &super::super::projected_field_values::IndexProjectionSource<'_>,
        entries: &[RelationJoinEntry],
    ) -> Result<
        Vec<crate::contracts::identity::data::record_ids::EntityId>,
        BoundedRelationJoinLookupDenial,
    > {
        self.verify_external_endpoints(execution, source)?;
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::with_capacity(entries.len());
        for entry in entries {
            let candidate = self.verify_entry(execution, source, entry)?;
            if !seen.insert(candidate) {
                return Err(self.corrupt());
            }
            candidates.push(candidate);
        }
        Ok(candidates)
    }

    fn verify_entry(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &super::super::projected_field_values::IndexProjectionSource<'_>,
        entry: &RelationJoinEntry,
    ) -> Result<
        crate::contracts::identity::data::record_ids::EntityId,
        BoundedRelationJoinLookupDenial,
    > {
        let shared = source
            .with_entity(execution, entry.shared_entity_id(), Clone::clone)
            .map_err(|cause| {
                BoundedRelationJoinLookupDenial::new(
                    BoundedRelationJoinLookupDenialKind::Execution(cause),
                    self.index_id,
                )
            })?
            .ok_or_else(|| self.corrupt())?;
        let left = source
            .with_relation(execution, entry.left_relation_id(), Clone::clone)
            .map_err(|cause| {
                BoundedRelationJoinLookupDenial::new(
                    BoundedRelationJoinLookupDenialKind::Execution(cause),
                    self.index_id,
                )
            })?
            .ok_or_else(|| self.corrupt())?;
        let right = source
            .with_relation(execution, entry.right_relation_id(), Clone::clone)
            .map_err(|cause| {
                BoundedRelationJoinLookupDenial::new(
                    BoundedRelationJoinLookupDenialKind::Execution(cause),
                    self.index_id,
                )
            })?
            .ok_or_else(|| self.corrupt())?;
        if self.entry_matches(entry, &shared, &left, &right) {
            Ok(entry.shared_entity_id())
        } else {
            Err(self.corrupt())
        }
    }

    fn entry_matches(
        &self,
        entry: &RelationJoinEntry,
        shared: &crate::contracts::storage::data::read_records::EntityReadRecord,
        left: &crate::contracts::storage::data::read_records::RelationReadRecord,
        right: &crate::contracts::storage::data::read_records::RelationReadRecord,
    ) -> bool {
        let left_endpoints = super::super::projected_field_values::join_endpoints(
            left,
            self.join.left().shared_endpoint(),
        );
        let right_endpoints = super::super::projected_field_values::join_endpoints(
            right,
            self.join.right().shared_endpoint(),
        );
        shared.kind.kind_id == self.join.shared_entity_kind()
            && left.kind.kind_id == self.join.left().relation_kind()
            && right.kind.kind_id == self.join.right().relation_kind()
            && left_endpoints == (entry.shared_entity_id(), self.left_entity_id)
            && right_endpoints == (entry.shared_entity_id(), self.right_entity_id)
    }

    fn corrupt(&self) -> BoundedRelationJoinLookupDenial {
        BoundedRelationJoinLookupDenial::new(
            BoundedRelationJoinLookupDenialKind::CorruptIndexEntries,
            self.index_id,
        )
    }
}

fn certify_storage_parity(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &super::super::projected_field_values::IndexProjectionSource<'_>,
    verification: &RelationJoinVerification,
    request: &BoundedRelationJoinLookupRequest,
    indexed: &BoundedRelationJoinLookupOutcome,
) -> Result<(), BoundedRelationJoinLookupDenial> {
    let expected = super::super::projected_field_values::joined_rows_for_pair(
        execution,
        source,
        verification.join,
        request.left_entity_id(),
        request.right_entity_id(),
    )
    .map_err(|cause| {
        denial(
            BoundedRelationJoinLookupDenialKind::Execution(cause),
            request,
        )
    })?;
    let expected_overflowed = expected.len() > request.candidate_limit();
    let expected_ids = expected
        .iter()
        .take(request.candidate_limit())
        .map(|entry| entry.shared_entity_id())
        .collect::<Vec<_>>();
    if expected_ids == indexed.candidate_entity_ids() && expected_overflowed == indexed.overflowed()
    {
        Ok(())
    } else {
        Err(denial(
            BoundedRelationJoinLookupDenialKind::StorageParityMismatch,
            request,
        ))
    }
}

fn corrupt(request: &BoundedRelationJoinLookupRequest) -> BoundedRelationJoinLookupDenial {
    denial(
        BoundedRelationJoinLookupDenialKind::CorruptIndexEntries,
        request,
    )
}

fn denial(
    kind: BoundedRelationJoinLookupDenialKind,
    request: &BoundedRelationJoinLookupRequest,
) -> BoundedRelationJoinLookupDenial {
    BoundedRelationJoinLookupDenial::new(kind, request.index_id())
}
