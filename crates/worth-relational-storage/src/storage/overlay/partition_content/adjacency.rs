use crate::internal_port::storage::substrate::digest_index::DigestIndexOwnerPort as _;
pub mod reconstruction;
use super::{hash_value, PartitionContentDigestError};
use crate::storage::partition::SparseAdjacencyTable;
use crate::storage::substrate::DigestIndex;
use crate::storage::substrate::{SharedMap, StorageAllocationVisitor};

#[derive(Debug, Clone, Default)]
pub(super) struct AdjacencyContentIndex {
    slots: DigestIndex,
    memberships: SharedMap<usize, DigestIndex>,
    membership_bytes: u64,
}

impl AdjacencyContentIndex {
    pub(super) fn update(
        &mut self,
        current: &SparseAdjacencyTable,
        previous: &SparseAdjacencyTable,
        slots: impl IntoIterator<Item = usize>,
    ) -> Result<u64, PartitionContentDigestError> {
        let mut hashed = 0;
        for slot in slots {
            let old = previous.get(slot);
            let mut membership = self.memberships.get(&slot).cloned().unwrap_or_default();
            let old_bytes = membership.allocation_bytes();
            if let Some(current) = current.get(slot) {
                for (id, present) in current.changed_current_memberships(old) {
                    let key = ((id.partition_id.as_u32() as u128) << 96)
                        | ((id.slot_index() as u128) << 32)
                        | id.generation_value() as u128;
                    membership.set(
                        key,
                        present
                            .then(|| hash_value(b"relation-membership", &id))
                            .transpose()?,
                    )?;
                    hashed += u64::from(present);
                }
                self.slots.set(slot as u128, Some(membership.digest()))?;
                self.membership_bytes = self
                    .membership_bytes
                    .checked_sub(old_bytes)
                    .ok_or(PartitionContentDigestError::AllocationAccountingOverflow)?
                    .checked_add(membership.allocation_bytes())
                    .ok_or(PartitionContentDigestError::AllocationAccountingOverflow)?;
                self.memberships.insert(slot, membership);
            } else {
                self.slots.set(slot as u128, None)?;
                self.memberships.remove(&slot);
                self.membership_bytes = self
                    .membership_bytes
                    .checked_sub(old_bytes)
                    .ok_or(PartitionContentDigestError::AllocationAccountingOverflow)?;
            }
        }
        Ok(hashed)
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        self.slots.digest()
    }
    pub(super) fn slots_index(&self) -> &DigestIndex {
        &self.slots
    }
    pub(super) fn allocation_bytes(&self) -> u64 {
        self.slots.allocation_bytes() + self.memberships.allocation_bytes() + self.membership_bytes
    }
    pub(super) fn visit_allocations(&self, visitor: &mut dyn StorageAllocationVisitor) {
        self.slots.visit_allocations(visitor);
        self.memberships
            .visit_allocations(false, visitor, &mut |set, allocation, visitor| {
                if allocation.visit(visitor) {
                    set.visit_allocations(visitor);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::data::{AdjacencyBackend, AdjacencyPolicy};
    use crate::identity::data::{KindId, PartitionId, RelationId};

    #[test]
    fn cold_adjacency_bulk_commitment_matches_incremental_construction() {
        let policy = AdjacencyPolicy {
            backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
            small_degree_inline_capacity: 4,
        };
        let mut table = SparseAdjacencyTable::default();
        for slot in [0, 1, 64, 127] {
            table.ensure(slot, &policy);
        }
        table
            .get_mut(1)
            .unwrap()
            .insert(KindId(7), RelationId::new(PartitionId::main(), 3, 1));
        table
            .get_mut(64)
            .unwrap()
            .insert(KindId(8), RelationId::new(PartitionId::main(), 5, 2));
        let slots = [0, 1, 64, 127];
        let mut cold = AdjacencyContentIndex::default();
        let mut incremental = AdjacencyContentIndex::default();
        assert_eq!(
            crate::storage::residency::resident_history::inspect_reconstruction_fixture(
                |lane, work| cold.rebuild(lane, work, None, &table)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            incremental
                .update(&table, &SparseAdjacencyTable::default(), slots)
                .unwrap(),
            2
        );
        assert_eq!(cold.digest(), incremental.digest());
        assert_eq!(cold.allocation_bytes(), incremental.allocation_bytes());
    }
}
