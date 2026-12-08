//! Reuse exact segment membership during the historical naming-run search.
use std::{collections::BTreeSet, mem::size_of};

use crate::physical_runtime::cache::staging::OperationAllocationGrant;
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

enum GenerationSet<'a> {
    Small(&'a [u64]),
    Wide(&'a BTreeSet<u64>),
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
        self.with_generations(
            reader,
            allocation,
            root,
            segment,
            |generations| match generations {
                GenerationSet::Small(generations) => generations.contains(&generation),
                GenerationSet::Wide(generations) => generations.contains(&generation),
            },
        )
    }

    pub(super) fn for_each_sealed<'reader>(
        &mut self,
        reader: impl FnOnce() -> SegmentMembershipReader<'reader>,
        allocation: &OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        segment: u64,
        visit: impl FnMut(u64),
    ) -> Result<(), BootstrapTransitionFailure> {
        self.with_generations(
            reader,
            allocation,
            root,
            segment,
            |generations| match generations {
                GenerationSet::Small(generations) => generations.iter().copied().for_each(visit),
                GenerationSet::Wide(generations) => generations.iter().copied().for_each(visit),
            },
        )
    }

    fn with_generations<'reader, T>(
        &mut self,
        reader: impl FnOnce() -> SegmentMembershipReader<'reader>,
        allocation: &OperationAllocationGrant,
        root: &DurablePhysicalRootManifest,
        segment: u64,
        use_generations: impl FnOnce(GenerationSet<'_>) -> T,
    ) -> Result<T, BootstrapTransitionFailure> {
        let Some(reference) = root.segment_root() else {
            return Ok(use_generations(GenerationSet::Small(&[])));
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
            return Ok(use_generations(GenerationSet::Small(
                &cached.generations[..cached.count],
            )));
        }

        let segment_id =
            PhysicalSegmentId::from_raw(segment).map_err(|_| current_root_damaged())?;
        let mut generations = [0; GENERATIONS];
        let mut count = 0;
        let mut wide: Option<BTreeSet<u64>> = None;
        reader()
            .visit_segment_entries(
                allocation,
                segment_id,
                &mut ManifestDiscoveryCounterSnapshot::default(),
                |entry| {
                    let generation = entry.data_generation();
                    if let Some(wide) = &mut wide {
                        wide.insert(generation);
                    } else if !generations[..count].contains(&generation) {
                        if let Some(slot) = generations.get_mut(count) {
                            *slot = generation;
                            count += 1;
                        } else {
                            wide = Some(generations.into_iter().chain([generation]).collect());
                        }
                    }
                },
            )
            .map_err(membership_failure)?;
        if let Some(wide) = &wide {
            return Ok(use_generations(GenerationSet::Wide(wide)));
        }
        generations[..count].sort_unstable();
        if let Some(index) = index {
            self.slots[index] = Some(Membership {
                tree,
                capacity,
                reference,
                segment,
                generations,
                count,
            });
        }
        Ok(use_generations(GenerationSet::Small(&generations[..count])))
    }
}
