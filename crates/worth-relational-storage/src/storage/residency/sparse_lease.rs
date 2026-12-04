//! Sparse edit custody (Store M4.8b): a cold region whose whole Head exceeds
//! its pool prepares a local edit from its summary, the verified bytes of the
//! head pages it touches and only the rows it reads. The lease never stands
//! in for the cell's Head lease (symbol admission is keyed per cell): its view
//! answers point questions about decoded rows and authenticated absences and
//! records a miss for anything else, so a provisional round that needs
//! another row or the whole region is discarded before its answer escapes,
//! exactly like a cold-region miss.
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::identity::data::PartitionId;
use crate::storage::data::region_head_pages::{RegionHeadPage, RegionHeadPageRoster};
use crate::storage::overlay::PartitionState;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::residency::working_set::WorkingSetCharge;

/// What a sparse round lacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SparseNeed {
    /// The row (and adjacency) of `slot` in `domain`.
    Slot(SlotDomain, u64),
    /// A whole-region question: only the whole Head answers it.
    Whole,
}

/// The probe round that records a sparse view's misses.
pub trait SparseMissSink: Sync {
    fn sparse_miss(&self, partition: PartitionId, base: bool, need: SparseNeed);
}

/// The decoded rows and verified page bytes of one sparse lease.
#[derive(Debug)]
pub struct SparseRegionImage {
    /// The decoded rows, their adjacency entries and bits, at local rows.
    pub partition: PartitionState,
    /// Each decoded row as a one-row page with its slot's facts, by
    /// `(domain, slot)`.
    pub rows: BTreeMap<(SlotDomain, u64), Arc<RegionHeadPage>>,
    /// Verified head page payloads by `(domain, first_slot)`.
    pub pages: BTreeMap<(SlotDomain, u64), Arc<[u8]>>,
    /// The summary member's decoded frame payload.
    pub summary: Arc<[u8]>,
    pub required_symbols: Vec<crate::symbols::data::Symbol>,
    pub _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

#[derive(Debug)]
struct SparseCustody {
    image: SparseRegionImage,
    roster: Arc<RegionHeadPageRoster>,
    slot_counts: (usize, usize),
    domain_ends: (u64, u64),
    _charge: Option<WorkingSetCharge>,
    _predecessor: Option<RelationalRegionSparseLease>,
}

/// A counted sparse residency; dropping the last clone returns its bytes.
#[derive(Debug, Clone)]
pub struct RelationalRegionSparseLease(Arc<SparseCustody>);

impl RelationalRegionSparseLease {
    pub(super) fn charged(
        image: SparseRegionImage,
        roster: Arc<RegionHeadPageRoster>,
        slot_counts: (usize, usize),
        domain_ends: (u64, u64),
        charge: Option<WorkingSetCharge>,
        predecessor: Option<RelationalRegionSparseLease>,
    ) -> Self {
        Self(Arc::new(SparseCustody {
            image,
            roster,
            slot_counts,
            domain_ends,
            _charge: charge,
            _predecessor: predecessor,
        }))
    }

    pub fn image(&self) -> &SparseRegionImage {
        &self.0.image
    }

    /// Whether `slot` is answerable: decoded, or absent from every page.
    pub fn holds_slot(&self, domain: SlotDomain, slot: u64) -> bool {
        // A slot beyond the admitted chunk domain cannot have a predecessor
        // row, even if an earlier slot shares its final aligned head page.
        let end = match domain {
            SlotDomain::Entity => self.0.domain_ends.0,
            SlotDomain::Relation => self.0.domain_ends.1,
        };
        slot >= end
            || self.0.roster.page_for(domain, slot).is_none()
            || self.0.image.rows.contains_key(&(domain, slot))
    }

    /// The provisional view one probe round reads; `sink` records its misses.
    pub fn view<'l>(
        &'l self,
        sink: &'l dyn SparseMissSink,
        base: bool,
    ) -> super::RelationalRegionHeadView<'l> {
        super::RelationalRegionHeadView::sparse(
            &self.0.image.partition,
            SparseProbe {
                lease: self,
                sink,
                base,
            },
        )
    }
}

/// A sparse view's coverage check and miss recorder.
#[derive(Clone, Copy)]
pub struct SparseProbe<'l> {
    lease: &'l RelationalRegionSparseLease,
    sink: &'l dyn SparseMissSink,
    base: bool,
}

impl SparseProbe<'_> {
    /// Whether the view can answer about `slot`: its row is decoded or the
    /// roster names no page for it (an authenticated absence).
    pub fn admits(self, domain: SlotDomain, slot: usize) -> bool {
        let slot = slot as u64;
        let held = self.lease.holds_slot(domain, slot);
        if !held {
            self.miss(SparseNeed::Slot(domain, slot));
        }
        held
    }

    /// Records that the question needs the whole region.
    pub fn whole(self) {
        self.miss(SparseNeed::Whole);
    }

    /// The region's physical row count of `domain`, not the loaded rows'.
    pub fn slot_count(self, domain: SlotDomain) -> usize {
        match domain {
            SlotDomain::Entity => self.lease.0.slot_counts.0,
            SlotDomain::Relation => self.lease.0.slot_counts.1,
        }
    }

    fn miss(self, need: SparseNeed) {
        let partition = self.lease.0.image.partition.partition_id;
        self.sink.sparse_miss(partition, self.base, need);
    }
}
