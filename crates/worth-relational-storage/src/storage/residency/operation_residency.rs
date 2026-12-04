//! Operation-scoped residency custody (Store M4 D1).
//!
//! Roots and editions retain only durable member custody. Every lease an
//! operation admits lives here, so the read views it lends are bounded by the
//! operation that owns this value: dropping it releases each counted borrow and
//! its strong `Arc<ResidentRegion>`, and a bound cell becomes evictable again.
//!
//! Slots are append-only and never move, so a lent view stays valid for as long
//! as the scope is borrowed. Slots are keyed by cell identity, which the slot
//! itself pins, so one scope can serve several roots that share cells.
use super::{Full, Head, RelationalRegionResidency, RelationalResidencyLease};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

const FIRST_SEGMENT: usize = 8;
const SEGMENTS: usize = 48;

#[derive(Debug, Default)]
pub(super) struct ScopedRegion {
    cell: OnceLock<Arc<RelationalRegionResidency>>,
    pub(super) full: OnceLock<RelationalResidencyLease<Full>>,
    pub(super) head: OnceLock<RelationalResidencyLease<Head>>,
    /// Sparse edit custody, newest last; never stands in for `head`.
    pub(super) sparse: [OnceLock<super::RelationalRegionSparseLease>; 4],
}

#[derive(Debug)]
pub struct OperationResidency {
    occupied: OnceLock<Box<dyn OccupiedRegionBacking>>,
}

type RegionSegments = [OnceLock<Box<[ScopedRegion]>>; SEGMENTS];

/// Allocated only on an actual residency demand. A single cell needs no map
/// or segment directory, and a consultation that takes no lease needs neither.
#[derive(Debug)]
struct OccupiedRegions {
    first: ScopedRegion,
    positions: Mutex<BTreeMap<usize, usize>>,
    segments: OnceLock<Box<RegionSegments>>,
}

// Keep the existing lazy allocation while sealing the concrete region graph.
trait OccupiedRegionBacking: std::fmt::Debug + Send + Sync {
    fn regions(&self) -> &OccupiedRegions;
}

impl OccupiedRegionBacking for OccupiedRegions {
    fn regions(&self) -> &OccupiedRegions {
        self
    }
}

impl Default for OperationResidency {
    fn default() -> Self {
        Self::new()
    }
}

fn locate(position: usize) -> (usize, usize) {
    let segment = (position / FIRST_SEGMENT + 1).ilog2() as usize;
    let start = FIRST_SEGMENT * ((1 << segment) - 1);
    (segment, position - start)
}

impl OperationResidency {
    pub fn new() -> Self {
        Self {
            occupied: OnceLock::new(),
        }
    }

    /// Distinct cells this operation has touched.
    pub fn len(&self) -> usize {
        self.occupied
            .get()
            .map_or(0, |backing| 1 + backing.regions().positions().len())
    }

    pub fn is_empty(&self) -> bool {
        self.occupied.get().is_none()
    }

    fn cell_key(cell: &Arc<RelationalRegionResidency>) -> usize {
        #[expect(
            clippy::disallowed_methods,
            reason = "The slot pins the allocation used as its lookup key; order is never observed"
        )]
        let key = Arc::as_ptr(cell) as usize;
        key
    }

    /// The slot already holding custody for `cell`, if this operation has one.
    pub(super) fn existing(&self, cell: &Arc<RelationalRegionResidency>) -> Option<&ScopedRegion> {
        let regions = self.occupied.get()?.regions();
        if regions.is_first(cell) {
            return Some(&regions.first);
        }
        let position = *regions.positions().get(&Self::cell_key(cell))?;
        Some(regions.at(position))
    }

    /// The slot for `cell`, allocated on first use. The slot pins the cell, so
    /// its address key cannot be reused while this scope lives.
    pub(super) fn slot(&self, cell: &Arc<RelationalRegionResidency>) -> &ScopedRegion {
        let regions = self
            .occupied
            .get_or_init(|| {
                Box::new(OccupiedRegions {
                    first: ScopedRegion {
                        cell: OnceLock::from(cell.clone()),
                        ..ScopedRegion::default()
                    },
                    positions: Mutex::new(BTreeMap::new()),
                    segments: OnceLock::new(),
                })
            })
            .regions();
        if regions.is_first(cell) {
            return &regions.first;
        }
        let mut positions = regions.positions();
        let next = positions.len();
        let position = *positions.entry(Self::cell_key(cell)).or_insert(next);
        let slot = regions.at(position);
        let _ = slot.cell.set(cell.clone());
        drop(positions);
        slot
    }
}

impl OccupiedRegions {
    fn is_first(&self, cell: &Arc<RelationalRegionResidency>) -> bool {
        Arc::ptr_eq(
            self.first.cell.get().expect("first cell is installed"),
            cell,
        )
    }

    fn positions(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, usize>> {
        self.positions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn at(&self, position: usize) -> &ScopedRegion {
        let segments = self
            .segments
            .get_or_init(|| Box::new(std::array::from_fn(|_| OnceLock::new())));
        let (segment, offset) = locate(position);
        let slots = segments[segment].get_or_init(|| {
            (0..FIRST_SEGMENT << segment)
                .map(|_| ScopedRegion::default())
                .collect()
        });
        &slots[offset]
    }
}

#[cfg(test)]
mod tests {
    use super::locate;

    #[test]
    fn positions_fill_doubling_segments_without_gaps() {
        assert_eq!(locate(0), (0, 0));
        assert_eq!(locate(7), (0, 7));
        assert_eq!(locate(8), (1, 0));
        assert_eq!(locate(23), (1, 15));
        assert_eq!(locate(24), (2, 0));
    }
}
