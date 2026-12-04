//! Canonical incidence commitment indexed by endpoint slot in each direction.
//! An aligned head page owns complete slot buckets and can replace its subtrees.
use super::kind_projection::ProjectionCheckpoint;
use crate::identity::data::{KindId, RelationId};
use crate::internal_port::storage::substrate::digest_index::DigestIndexOwnerPort as _;
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::partition::RegionRelationProjection;
use crate::storage::substrate::digest_index::aligned::AlignedSubtree;
use crate::storage::substrate::maintenance::ReconstructionLane;
use crate::storage::substrate::{DigestIndex, SharedMap, StorageAllocationVisitor};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub(super) struct KindIndex([DirectionIndex; 2]);

#[derive(Debug, Clone, Default)]
struct DirectionIndex {
    buckets: SharedMap<usize, DigestIndex>,
    slots: DigestIndex,
    incidence_bytes: u64,
}

impl KindIndex {
    pub(super) fn rebuild(
        lane: &ReconstructionLane<'_>,
        projection: &[RegionRelationProjection],
        checkpoint: &mut ProjectionCheckpoint<'_>,
    ) -> Result<Self, Cause> {
        let rows = incidence_by_slot(projection, checkpoint)?;
        let [outgoing, incoming] = rows;
        Ok(Self([
            DirectionIndex::rebuild(lane, outgoing, checkpoint)?,
            DirectionIndex::rebuild(lane, incoming, checkpoint)?,
        ]))
    }

    /// O(log slots + log degree) persistent paths. The relation kind is
    /// issued by the mutation and cannot change for a relation identity.
    pub(super) fn update(
        &mut self,
        relation: RelationId,
        kind: KindId,
        incoming: bool,
        slot: usize,
        present: bool,
        checkpoint: &mut ProjectionCheckpoint<'_>,
    ) -> Result<(), Cause> {
        self.0[usize::from(incoming)].update(slot, relation, kind, present, checkpoint)
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        commitment(self.0.each_ref().map(|index| index.slots.digest()))
    }

    pub(super) fn page(
        &self,
        first: u64,
        span_bits: u32,
    ) -> Result<[Option<AlignedSubtree>; 2], Cause> {
        let root = |index: &DirectionIndex| {
            index
                .slots
                .aligned_subtree(first, span_bits)
                .map_err(|_| Cause::IntegrityMismatch)
        };
        Ok([root(&self.0[0])?, root(&self.0[1])?])
    }

    pub(super) fn allocation_bytes(&self) -> u64 {
        self.0
            .iter()
            .map(|index| {
                index.buckets.allocation_bytes()
                    + index.slots.allocation_bytes()
                    + index.incidence_bytes
            })
            .sum()
    }

    pub(super) fn visit_allocations(&self, visitor: &mut dyn StorageAllocationVisitor) {
        for index in &self.0 {
            index.slots.visit_allocations(visitor);
            index
                .buckets
                .visit_allocations(false, visitor, &mut |bucket, allocation, visitor| {
                    if allocation.visit(visitor) {
                        bucket.visit_allocations(visitor);
                    }
                });
        }
    }
}

type IncidenceBySlot = BTreeMap<usize, Vec<(u128, [u8; 32])>>;

fn incidence_by_slot(
    projection: &[RegionRelationProjection],
    checkpoint: &mut ProjectionCheckpoint<'_>,
) -> Result<[IncidenceBySlot; 2], Cause> {
    let mut rows = [BTreeMap::new(), BTreeMap::new()];
    let mut previous = None;
    for entry in projection {
        checkpoint(1, 0)?;
        if previous.is_some_and(|id| id >= entry.relation)
            || entry.outgoing.is_empty() && entry.incoming.is_empty()
        {
            return Err(Cause::IntegrityMismatch);
        }
        previous = Some(entry.relation);
        let key = relation_key(entry.relation);
        let digest = kind_digest(entry.kind);
        for (slots, rows) in [&entry.outgoing, &entry.incoming]
            .into_iter()
            .zip(&mut rows)
        {
            for &slot in slots {
                checkpoint(1, 512)?;
                rows.entry(slot)
                    .or_insert_with(Vec::new)
                    .push((key, digest));
            }
        }
    }
    Ok(rows)
}

impl DirectionIndex {
    fn rebuild(
        lane: &ReconstructionLane<'_>,
        rows: IncidenceBySlot,
        checkpoint: &mut ProjectionCheckpoint<'_>,
    ) -> Result<Self, Cause> {
        let mut buckets = Vec::new();
        let mut slots = Vec::new();
        let mut incidence_bytes = 0;
        for (slot, entries) in rows {
            checkpoint(1, 1024)?;
            let bucket = DigestIndex::cold(lane, &entries).map_err(|_| Cause::IntegrityMismatch)?;
            slots.push((slot as u128, bucket.digest()));
            incidence_bytes += bucket.allocation_bytes();
            buckets.push((slot, bucket));
        }
        Ok(Self {
            buckets: SharedMap::from_sorted_unique(buckets),
            slots: DigestIndex::cold(lane, &slots).map_err(|_| Cause::IntegrityMismatch)?,
            incidence_bytes,
        })
    }

    fn update(
        &mut self,
        slot: usize,
        relation: RelationId,
        kind: KindId,
        present: bool,
        checkpoint: &mut ProjectionCheckpoint<'_>,
    ) -> Result<(), Cause> {
        checkpoint(self.buckets.navigation_work_bound() as u64, 0)?;
        let mut bucket = self.buckets.get(&slot).cloned().unwrap_or_default();
        let key = relation_key(relation);
        if bucket
            .contains_key(key)
            .map_err(|_| Cause::IntegrityMismatch)?
            == present
        {
            return Ok(());
        }
        let old_bytes = bucket.allocation_bytes();
        let (membership_work, membership_bytes) = bucket.edit_quote(key);
        let (slot_work, slot_bytes) = self.slots.edit_quote(slot as u128);
        let bytes = self
            .buckets
            .adoption_allocation_bound()
            .and_then(|bytes| bytes.checked_add(membership_bytes))
            .and_then(|bytes| bytes.checked_add(slot_bytes))
            .ok_or(Cause::MemoryExhausted)?;
        checkpoint(membership_work + slot_work, bytes)?;
        bucket
            .set(key, present.then(|| kind_digest(kind)))
            .map_err(|_| Cause::IntegrityMismatch)?;
        let empty = bucket.is_empty();
        self.incidence_bytes = self
            .incidence_bytes
            .checked_sub(old_bytes)
            .and_then(|bytes| bytes.checked_add(if empty { 0 } else { bucket.allocation_bytes() }))
            .ok_or(Cause::MemoryExhausted)?;
        self.slots
            .set(slot as u128, (!empty).then(|| bucket.digest()))
            .map_err(|_| Cause::IntegrityMismatch)?;
        if empty {
            self.buckets.remove(&slot);
        } else {
            self.buckets.insert(slot, bucket);
        }
        Ok(())
    }
}

pub(super) fn commitment(directions: [[u8; 32]; 2]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.region-kind-authority.v4\0");
    for digest in directions {
        hash.update(digest);
    }
    hash.finalize().into()
}

fn kind_digest(kind: KindId) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.region-kind-membership.v1\0");
    hash.update(kind.0.to_be_bytes());
    hash.finalize().into()
}

fn relation_key(id: RelationId) -> u128 {
    ((id.partition_id.as_u32() as u128) << 96)
        | ((id.slot_index() as u128) << 32)
        | id.generation_value() as u128
}
