//! The entry count of the committed record routing root, read only when the
//! successor bound would otherwise charge a canonical repack it cannot rule
//! out. The root was staged by the commit that produced it, so this read is
//! ordinarily resident.
use std::num::NonZeroU64;

use crate::physical_runtime::cache::staging::PhysicalOperationAllocationScope;
use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalRootRoutingBlock};

use super::successor_frames::RoutingRootFanout;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestReader,
};
use crate::physical_runtime::record_serving::publication::director::RecordPublicationDirector;

impl RecordPublicationDirector {
    /// The routing root's entries, or `Unread` when the root cannot be read:
    /// the bound then keeps charging a full routing root.
    pub(super) fn routing_root_fanout(
        &self,
        root: &DurablePhysicalRootManifest,
    ) -> RoutingRootFanout {
        let Some(reference) = root.routing_root() else {
            return RoutingRootFanout::Unread;
        };
        let page = u64::from(self.roots.format.declaration().page_size().bytes());
        let Some(allocation) = NonZeroU64::new(page).and_then(|bytes| {
            self.roots
                .residency
                .begin_operation(PhysicalOperationAllocationScope::ForegroundRead, bytes)
                .ok()
        }) else {
            return RoutingRootFanout::Unread;
        };
        let reader = ManifestReader::serving(
            self.roots.residency.clone(),
            self.roots.format,
            self.roots.access,
            root.clone(),
        );
        let mut discovery = ManifestDiscoveryCounterSnapshot::default();
        match reader.read_block(&allocation, reference, &mut discovery) {
            Ok(PhysicalRootRoutingBlock::Branch { children, .. }) => {
                RoutingRootFanout::Read(children.len() as u64)
            }
            Ok(PhysicalRootRoutingBlock::Leaf { entries, .. }) => {
                RoutingRootFanout::Read(entries.len() as u64)
            }
            Err(_) => RoutingRootFanout::Unread,
        }
    }
}
