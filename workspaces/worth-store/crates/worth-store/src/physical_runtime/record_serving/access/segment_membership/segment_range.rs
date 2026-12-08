use worth_store_physical_format::{
    PhysicalSegmentId, PhysicalSegmentMembershipBlock, RecordSegmentPageManifestEntry,
    SegmentManifestBlockReference,
};

use super::super::manifest_routing::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure};
use super::SegmentMembershipReader;

impl SegmentMembershipReader<'_> {
    /// Every current membership entry of one segment, in page order.
    ///
    /// Only blocks whose key range can hold the segment are read, so the cost
    /// is the routing height plus the leaves carrying that segment's pages. A
    /// segment holds at most its admitted page capacity, which bounds the
    /// returned entries.
    pub(in crate::physical_runtime::record_serving) fn segment_entries(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        segment: PhysicalSegmentId,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Vec<RecordSegmentPageManifestEntry>, ManifestLookupFailure> {
        let mut entries = Vec::new();
        self.visit_segment_entries(allocation, segment, counters, |entry| entries.push(entry))?;
        Ok(entries)
    }

    pub(in crate::physical_runtime::record_serving) fn visit_segment_entries(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        segment: PhysicalSegmentId,
        counters: &mut ManifestDiscoveryCounterSnapshot,
        mut visit: impl FnMut(RecordSegmentPageManifestEntry),
    ) -> Result<(), ManifestLookupFailure> {
        let Some(root) = self
            .root
            .segment_root()
            .filter(|root| spans_segment(*root, segment))
        else {
            return Ok(());
        };
        let mut first = Some(root);
        let mut pending = Vec::new();
        while let Some(reference) = first.take().or_else(|| pending.pop()) {
            match self.read_block(allocation, reference, counters)? {
                PhysicalSegmentMembershipBlock::Leaf { entries, .. } => entries
                    .into_iter()
                    .filter(|entry| entry.page_cell().segment_id() == segment)
                    .for_each(&mut visit),
                PhysicalSegmentMembershipBlock::Branch { children, .. } => pending.extend(
                    children
                        .into_iter()
                        .rev()
                        .filter(|child| spans_segment(*child, segment)),
                ),
            }
        }
        Ok(())
    }
}

impl SegmentMembershipReader<'_> {
    /// The smallest segment at or above `minimum` that membership names.
    ///
    /// Blocks are ordered by key and each child's key range is known, so one
    /// root-to-leaf path decides it: the cost is the routing height.
    pub(in crate::physical_runtime::record_serving) fn first_segment_from(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        minimum: u64,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Option<PhysicalSegmentId>, ManifestLookupFailure> {
        let reaches =
            |reference: &SegmentManifestBlockReference| reference.last().segment().get() >= minimum;
        let Some(mut reference) = self.root.segment_root().filter(|root| reaches(root)) else {
            return Ok(None);
        };
        loop {
            match self.read_block(allocation, reference, counters)? {
                PhysicalSegmentMembershipBlock::Leaf { entries, .. } => {
                    return Ok(entries
                        .into_iter()
                        .map(|entry| entry.page_cell().segment_id())
                        .find(|segment| segment.get() >= minimum));
                }
                PhysicalSegmentMembershipBlock::Branch { children, .. } => {
                    let Some(child) = children.into_iter().find(|child| reaches(child)) else {
                        return Ok(None);
                    };
                    reference = child;
                }
            }
        }
    }
}

fn spans_segment(reference: SegmentManifestBlockReference, segment: PhysicalSegmentId) -> bool {
    reference.first().segment() <= segment && segment <= reference.last().segment()
}
