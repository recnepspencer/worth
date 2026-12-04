use std::{mem::size_of, sync::Arc};

use worth_store_buffer_pool::OperationAllocationGrant;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlock,
};

use super::super::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure, ManifestReader,
};

/// Bootstrap-only cache of exact, authenticated routing blocks. Adjacent
/// root transitions can share immutable children and see the same newly
/// published block first as a successor and then as an older block.
pub(super) struct TransitionRoutes {
    slots: Vec<Option<CachedRoute>>,
    reserved: u64,
}

struct CachedRoute {
    tree: u64,
    capacity: u16,
    reference: ManifestBlockReference,
    value: Arc<PhysicalRootRoutingBlock>,
    bytes: u64,
}

impl TransitionRoutes {
    pub(super) fn new(
        grant: &OperationAllocationGrant,
        prior: &[DurablePhysicalRootManifest],
        current: &DurablePhysicalRootManifest,
    ) -> Self {
        let capacity = prior
            .iter()
            .fold(current.node_capacity(), |capacity, root| {
                capacity.max(root.node_capacity())
            });
        // Admission excludes this space from the transient traversal grant.
        // Reserve only a fraction so a tight grant can still run uncached.
        const MAX_BLOCKS: u64 = 4096;
        let slot_bytes = (size_of::<Option<CachedRoute>>() + size_of::<PhysicalRootRoutingBlock>())
            as u64
            + u64::from(capacity)
                * size_of::<CurrentPhysicalRecordPlacement>()
                    .max(size_of::<ManifestBlockReference>()) as u64
            + 2 * size_of::<usize>() as u64;
        let slots = MAX_BLOCKS.min(grant.bytes() / 8 / slot_bytes);
        let mut cache = Vec::new();
        let reserved = if cache.try_reserve_exact(slots as usize).is_ok() {
            cache.resize_with(slots as usize, || None);
            slots * slot_bytes
        } else {
            0
        };
        Self {
            slots: cache,
            reserved,
        }
    }

    pub(super) fn reserved(&self) -> u64 {
        self.reserved
    }

    pub(super) fn release(&mut self) {
        self.slots = Vec::new();
        self.reserved = 0;
    }

    pub(super) fn locate(
        &mut self,
        mut reference: ManifestBlockReference,
        record: PersistedRecordIdentity,
        read: &RouteRead<'_, '_>,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, ManifestLookupFailure> {
        if !reference.contains(record) {
            return Ok(None);
        }
        loop {
            let next = match self.block(reference, read)?.0.as_ref() {
                PhysicalRootRoutingBlock::Leaf { entries, .. } => {
                    return Ok(entries
                        .binary_search_by_key(&record, |entry| entry.record())
                        .ok()
                        .map(|index| entries[index]));
                }
                PhysicalRootRoutingBlock::Branch { children, .. } => child_at(children, record),
            };
            let Some(child) = next else {
                return Ok(None);
            };
            reference = child;
        }
    }

    pub(super) fn contains_reference(
        &mut self,
        mut candidate: ManifestBlockReference,
        older: ManifestBlockReference,
        read: &RouteRead<'_, '_>,
    ) -> Result<bool, ManifestLookupFailure> {
        loop {
            if candidate == older {
                return Ok(true);
            }
            if candidate.level() <= older.level()
                || candidate.first() > older.first()
                || candidate.last() < older.last()
            {
                return Ok(false);
            }
            let (block, _) = self.block(candidate, read)?;
            let PhysicalRootRoutingBlock::Branch { children, .. } = block.as_ref() else {
                return Ok(false);
            };
            let Some(child) = child_at(children, older.first()) else {
                return Ok(false);
            };
            candidate = child;
        }
    }

    pub(super) fn block(
        &mut self,
        reference: ManifestBlockReference,
        read: &RouteRead<'_, '_>,
    ) -> Result<(Arc<PhysicalRootRoutingBlock>, u64), ManifestLookupFailure> {
        let tree = read.root.tree_identity();
        let capacity = read.root.node_capacity();
        let index = reference.block().checked_rem(self.slots.len() as u64);
        if let Some(cached) = index.and_then(|index| self.slots[index as usize].as_ref())
            && cached.tree == tree
            && cached.capacity == capacity
            && cached.reference == reference
        {
            return Ok((Arc::clone(&cached.value), cached.bytes));
        }
        let (value, bytes) = read.reader.read_block_with_len(
            read.allocation,
            reference,
            &mut ManifestDiscoveryCounterSnapshot::default(),
        )?;
        let value = Arc::new(value);
        if let Some(index) = index {
            self.slots[index as usize] = Some(CachedRoute {
                tree,
                capacity,
                reference,
                value: Arc::clone(&value),
                bytes,
            });
        }
        Ok((value, bytes))
    }
}

pub(super) struct RouteRead<'a, 'reader> {
    pub(super) root: &'reader DurablePhysicalRootManifest,
    pub(super) reader: &'a ManifestReader<'reader>,
    pub(super) allocation: &'a OperationAllocationGrant,
}

fn child_at(
    children: &[ManifestBlockReference],
    record: PersistedRecordIdentity,
) -> Option<ManifestBlockReference> {
    children
        .get(children.partition_point(|child| child.last() < record))
        .copied()
        .filter(|child| child.contains(record))
}
