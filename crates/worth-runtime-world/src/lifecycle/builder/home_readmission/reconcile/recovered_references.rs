//! The references already reinstalled, by their recorded coordinates.
use super::{Denial, Observations, ReferenceKey};
use crate::durability::DurableWorldHead;
use worth_execution::ExecutionOrderedMap;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_relational::facade::branch::RecordedRelationalComponentReference;

pub(super) fn find<'a>(
    map: &'a Observations,
    head: &DurableWorldHead,
) -> Result<&'a crate::branch::ProductBranchObservation, Denial> {
    let observed = map.get(&key_of(head)).ok_or(Denial::MissingPredecessor)?;
    if observed.owner_identity().durable() != Some(head.branch.owner())
        || observed.branch_identity().name().as_str() != head.branch.name()
        || observed.selected_commit().ordinal() != head.commit.ordinal()
    {
        return Err(Denial::BranchLineage);
    }
    Ok(observed)
}

pub(super) fn insert<K: Ord + Clone, V: Clone>(
    map: &mut ExecutionOrderedMap<K, V>,
    key: &K,
    value: &V,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    map.insert_cloned_native_for_request(key, value, *request)
        .map_err(|cause| {
            Denial::Medium(crate::durability::WorldDurableMediumDenial::Ordered(cause))
        })
}

pub(super) fn key_of(head: &DurableWorldHead) -> ReferenceKey {
    (head.incarnation, head.generation)
}

/// Each reference occurrence retains its own descriptor. A commit's
/// original coordinates also locate its immutable component points.
#[derive(Default)]
pub(super) struct Descriptors {
    references: ExecutionOrderedMap<ReferenceKey, RecordedRelationalComponentReference>,
    origins: ExecutionOrderedMap<DurableCompositeCommitIdentity, ReferenceKey>,
}

impl Descriptors {
    pub(super) fn get(
        &self,
        head: &DurableWorldHead,
    ) -> Option<&RecordedRelationalComponentReference> {
        self.references.get(&key_of(head))
    }

    pub(super) fn origin(&self, commit: &DurableCompositeCommitIdentity) -> Option<&ReferenceKey> {
        self.origins.get(commit)
    }

    pub(super) fn original(
        &self,
        commit: &DurableCompositeCommitIdentity,
    ) -> Option<&RecordedRelationalComponentReference> {
        self.references.get(self.origin(commit)?)
    }

    pub(super) fn note_origin(
        &mut self,
        commit: DurableCompositeCommitIdentity,
        key: &ReferenceKey,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        if self.origin(&commit).is_none() {
            insert(&mut self.origins, &commit, key, request)?;
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        key: &ReferenceKey,
        value: &RecordedRelationalComponentReference,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        insert(&mut self.references, key, value, request)
    }
}
