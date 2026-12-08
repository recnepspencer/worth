//! Point routing through admitted frame bytes during a consecutive journal read.
use crate::physical_runtime::cache::staging::{OperationAllocationGrant, PhysicalResidencyDenial};
use worth_store_physical_format::{
    maximum_current_root_entries, CurrentPhysicalRecordPlacement, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlockView, RootRoutingCoordinateKey,
};

use super::{ManifestDiscoveryCounterSnapshot, ManifestLookupFailure, ManifestReader};

enum RouteStep {
    Found(Option<CurrentPhysicalRecordPlacement>),
    Descend(ManifestBlockReference),
}

impl ManifestReader<'_> {
    pub(in crate::physical_runtime::record_serving) fn locate_borrowed(
        &self,
        allocation: &OperationAllocationGrant,
        record: PersistedRecordIdentity,
        counters: &mut ManifestDiscoveryCounterSnapshot,
        scratch: &mut Vec<RootRoutingCoordinateKey>,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, ManifestLookupFailure> {
        let Some(mut reference) = self
            .root
            .routing_root()
            .filter(|root| root.contains(record))
        else {
            return Ok(None);
        };
        let required = usize::from(maximum_current_root_entries(self.format.declaration()));
        if scratch.capacity() < required {
            scratch
                .try_reserve_exact(required - scratch.len())
                .map_err(|_| {
                    ManifestLookupFailure::Residency(
                        PhysicalResidencyDenial::MetadataBudgetExceeded,
                    )
                })?;
        }
        loop {
            let ((step, comparisons), _) =
                self.project_borrowed(allocation, reference, counters, scratch, |view| {
                    point_step(view, record)
                })?;
            counters.observe_comparisons(comparisons);
            match step {
                RouteStep::Found(value) => return Ok(value),
                RouteStep::Descend(child) => reference = child,
            }
        }
    }
}

fn point_step(
    view: PhysicalRootRoutingBlockView<'_>,
    record: PersistedRecordIdentity,
) -> (RouteStep, usize) {
    if let Some(mut children) = view.children() {
        let (index, comparisons) = partition_indices(children.len(), |index| {
            view.children()
                .and_then(|mut children| children.nth(index))
                .is_some_and(|child| child.last() < record)
        });
        let step = children
            .nth(index)
            .filter(|child| child.contains(record))
            .map_or(RouteStep::Found(None), RouteStep::Descend);
        return (step, comparisons);
    }
    let mut entries = view.entries().expect("checked leaf");
    let (index, comparisons) = partition_indices(entries.len(), |index| {
        view.entries()
            .and_then(|mut entries| entries.nth(index))
            .is_some_and(|entry| entry.record() < record)
    });
    let entry = entries.nth(index).filter(|entry| entry.record() == record);
    (RouteStep::Found(entry), comparisons)
}

fn partition_indices(count: usize, mut before: impl FnMut(usize) -> bool) -> (usize, usize) {
    let mut left = 0;
    let mut right = count;
    let mut comparisons = 0;
    while left < right {
        let middle = left + (right - left) / 2;
        comparisons += 1;
        if before(middle) {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    (left, comparisons)
}
