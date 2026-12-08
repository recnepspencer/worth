use crate::physical_runtime::cache::staging::OperationAllocationGrant;
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, PageGenerationCell, PersistedRecordIdentity,
    PhysicalRecordSlot, SelectedRecordRouteMetadata,
};

use super::super::route_descent::{locate_along, RoutePath};
use super::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure, ManifestReader};

/// The selected routes of the records of copied pages, resolved under one
/// root. Each record is answered exactly as `ManifestReader::locate` answers
/// it, but along the path of the previous descent: a record inside that
/// descent's window is read from its leaf, and any other descends loading
/// only the levels whose reference changed. The records of a page, sharing a
/// leaf, load each block of their path once and descend once.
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
        let (reader, allocation) = (self.reader, self.allocation);
        let root = reader.root.routing_root();
        let located = locate_along(
            &mut self.path,
            root,
            record,
            &mut counters,
            |reference, counters| reader.read_shared_block(allocation, reference, counters),
        )?;
        let source = match located {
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
