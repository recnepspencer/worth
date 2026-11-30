//! `REG9` paged region heads: current rows in aligned slot pages.
//!
//! A region head member no longer carries its rows. They live in head page
//! members, one per aligned `HEAD_PAGE_SLOTS` range of one slot domain that
//! holds a row, an adjacency entry or a live/reclaimable bit. The leaf records
//! the page roster, so checkpoint custody pins every page without reading one,
//! and a point read faults exactly the page that holds its slot. A whole Head
//! readmission merges every page back into the same partition image the
//! region's producer captured.
use serde::{Deserialize, Serialize};

use crate::durability::medium::RelationalDurableMemberLocator;
use crate::storage::data::partition_checkpoint_image::PartitionCheckpointImage;
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::residency::chunked::slot_range::SlotDomain;

pub mod rows;
pub mod split;
#[cfg(test)]
mod tests;

/// Slots per head page; a power of two so one page is half a bitset word.
pub const HEAD_PAGE_SLOTS: u64 = 32;

/// The aligned first slot of the page holding `slot`.
pub const fn page_start(slot: u64) -> u64 {
    slot - slot % HEAD_PAGE_SLOTS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionHeadPageRef {
    pub domain: SlotDomain,
    pub first_slot: u64,
    pub locator: RelationalDurableMemberLocator,
}

/// Every head page of one region leaf, ascending by `(domain, first_slot)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionHeadPageRoster {
    pub pages: Vec<RegionHeadPageRef>,
}

impl RegionHeadPageRoster {
    /// Read-free admission: aligned pages, strictly ascending, no duplicates.
    pub fn validate(&self) -> Result<(), &'static str> {
        let aligned = self
            .pages
            .iter()
            .all(|page| page.first_slot % HEAD_PAGE_SLOTS == 0);
        let ascending = self.pages.windows(2).all(|pair| {
            (pair[0].domain, pair[0].first_slot) < (pair[1].domain, pair[1].first_slot)
        });
        match (aligned, ascending) {
            (true, true) => Ok(()),
            (false, _) => Err("region head page is not slot aligned"),
            (_, false) => Err("region head pages are not strictly ascending"),
        }
    }

    /// The page holding `slot` of `domain`, if any row, adjacency or bit is there.
    pub fn page_for(&self, domain: SlotDomain, slot: u64) -> Option<&RegionHeadPageRef> {
        let key = (domain, page_start(slot));
        self.pages
            .binary_search_by(|page| (page.domain, page.first_slot).cmp(&key))
            .ok()
            .map(|index| &self.pages[index])
    }

    pub fn members(&self) -> impl Iterator<Item = RelationalDurableMemberLocator> + '_ {
        self.pages.iter().map(|page| page.locator)
    }
}

/// One head page: the rows, adjacency entries and bitset bits of one aligned
/// slot range. `physical[i]` is the producer's physical row of the i-th row,
/// so a whole readmission restores the captured row order exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionHeadPage {
    pub domain: SlotDomain,
    pub first_slot: u64,
    pub physical: Vec<u64>,
    pub partition: PartitionCheckpointImage,
}

impl RegionHeadPage {
    /// Admits a decoded page as the page `reference` names: matching geometry,
    /// rows and entries only inside its range, and only its own domain's rows.
    pub fn admit_for(&self, reference: &RegionHeadPageRef) -> Result<(), Cause> {
        if self.domain != reference.domain || self.first_slot != reference.first_slot {
            return Err(Cause::Damaged);
        }
        split::admit_page(self)
    }
}
