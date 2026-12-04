//! Reuse exact segment membership during the historical naming-run search.
use std::mem::size_of;

use worth_store_buffer_pool::OperationAllocationGrant;
use worth_store_physical_format::{
    DurablePhysicalRootManifest, PhysicalSegmentId, SegmentManifestBlockReference,
};

use super::super::super::access::{
    manifest_routing::ManifestDiscoveryCounterSnapshot, segment_membership::SegmentMembershipReader,
};
use super::{current_root_damaged, membership_failure, BootstrapTransitionFailure};

const GENERATIONS: usize = 16;
const MAX_SLOTS: usize = 128;

struct Membership {
    tree: u64,
    capacity: u16,
    reference: SegmentManifestBlockReference,
    segment: u64,
    generations: [u64; GENERATIONS],
    count: usize,
}

/// Reuse small generation sets from the same authenticated membership tree.
/// Wider membership remains with the checked reader.
pub(super) struct SegmentMemberships {
    slots: Vec<Option<Membership>>,
}

impl SegmentMemberships {
    pub(super) fn new(allocation: &OperationAllocationGrant) -> Self {
        let slots = MAX_SLOTS.min(
            usize::try_from(allocation.bytes() / 8 / size_of::<Option<Membership>>() as u64)
                .unwrap_or(usize::MAX),
        );
        let mut cache = Vec::new();
        if cache.try_reserve_exact(slots).is_ok() {
            cache.resize_with(slots, || None);
        }
        Self { slots: cache }
    }

    pub(super) fn names<'reader>(
        &mut self,
        reader: impl FnOnce() -> SegmentMembershipReader<'reader>,
        allocation: &OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        (segment, generation): (u64, u64),
    ) -> Result<bool, BootstrapTransitionFailure> {
        if root.last_inline_segment().is_some_and(|tail| {
            tail.segment_id().get() == segment && tail.generation().get() == generation
        }) {
            return Ok(true);
        }
        let Some(reference) = root.segment_root() else {
            return Ok(false);
        };
        let tree = root.tree_identity();
        let capacity = root.node_capacity();
        let index = reference
            .block()
            .wrapping_mul(31)
            .wrapping_add(segment)
            .checked_rem(self.slots.len() as u64)
            .map(|index| index as usize);
        if let Some(cached) = index.and_then(|index| self.slots[index].as_ref())
            && cached.tree == tree
            && cached.capacity == capacity
            && cached.reference == reference
            && cached.segment == segment
        {
            return Ok(cached.generations[..cached.count].contains(&generation));
        }

        let segment_id =
            PhysicalSegmentId::from_raw(segment).map_err(|_| current_root_damaged())?;
        let entries = reader()
            .segment_entries(
                allocation,
                segment_id,
                &mut ManifestDiscoveryCounterSnapshot::default(),
            )
            .map_err(membership_failure)?;
        let names = entries
            .iter()
            .any(|entry| entry.data_generation() == generation);
        if let Some(index) = index {
            let mut generations = [0; GENERATIONS];
            let mut count = 0;
            for entry in entries {
                let generation = entry.data_generation();
                if !generations[..count].contains(&generation) {
                    let Some(slot) = generations.get_mut(count) else {
                        return Ok(names);
                    };
                    *slot = generation;
                    count += 1;
                }
            }
            self.slots[index] = Some(Membership {
                tree,
                capacity,
                reference,
                segment,
                generations,
                count,
            });
        }
        Ok(names)
    }
}
