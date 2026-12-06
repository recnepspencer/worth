use worth_store_buffer_pool::OperationAllocationGrant;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, ManifestBlockReference, PageGenerationCell,
    PersistedRecordIdentity, PhysicalRecordSlot, PhysicalRootRoutingBlock,
    SelectedRecordRouteMetadata,
};

use super::super::route_descent::{locate_through, RouteBlocks, RoutePath};
use super::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure, ManifestReader};

/// The selected routes of the records of copied pages, resolved under one
/// root. Each record descends exactly as `ManifestReader::locate` does, but
/// through the path of the previous record's descent, so consecutive records
/// sharing a leaf (the records of a page) load each block of their path once.
pub(in crate::physical_runtime::record_serving) struct SelectedInlineRoutes<'routes, 'media> {
    reader: &'routes ManifestReader<'media>,
    allocation: &'routes OperationAllocationGrant,
    path: RoutePath,
}

impl<'media> ManifestReader<'media> {
    pub(in crate::physical_runtime::record_serving) fn selected_inline_routes<'routes>(
        &'routes self,
        allocation: &'routes OperationAllocationGrant,
    ) -> SelectedInlineRoutes<'routes, 'media> {
        SelectedInlineRoutes {
            reader: self,
            allocation,
            path: RoutePath::default(),
        }
    }
}

impl SelectedInlineRoutes<'_, '_> {
    /// A retired route may leave an old physical slot in a reusable page.
    /// Its bytes are not remapped into the new selected root.
    pub(in crate::physical_runtime::record_serving) fn metadata_if_routed(
        &mut self,
        record: PersistedRecordIdentity,
        page: PageGenerationCell,
        slot: PhysicalRecordSlot,
        slot_generation: u64,
        payload_bytes: u64,
    ) -> Result<Option<SelectedRecordRouteMetadata>, ManifestLookupFailure> {
        let mut counters = ManifestDiscoveryCounterSnapshot::default();
        let root = self.reader.root.routing_root();
        let mut blocks = PathRouteBlocks {
            reader: self.reader,
            allocation: self.allocation,
            path: &mut self.path,
        };
        let source = match locate_through(&mut blocks, root, record, &mut counters)? {
            None => return Ok(None),
            Some(CurrentPhysicalRecordPlacement::Inline(source)) => source,
            Some(_) => return Err(ManifestLookupFailure::Damaged),
        };
        if source.page_cell() != page
            || source.slot() != slot
            || source.slot_generation() != slot_generation
            || source.payload_bytes() != payload_bytes
        {
            return Err(ManifestLookupFailure::Damaged);
        }
        Ok(Some(source.route_metadata()))
    }
}

/// Levels read from the route path, loaded through the reader when absent.
struct PathRouteBlocks<'path, 'reader, 'media> {
    reader: &'reader ManifestReader<'media>,
    allocation: &'reader OperationAllocationGrant,
    path: &'path mut RoutePath,
}

impl RouteBlocks for PathRouteBlocks<'_, '_, '_> {
    type Failure = ManifestLookupFailure;

    fn block(
        &mut self,
        depth: usize,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, ManifestLookupFailure> {
        let (reader, allocation) = (self.reader, self.allocation);
        self.path.block(depth, reference, || {
            reader.read_shared_block(allocation, reference, counters)
        })
    }
}
