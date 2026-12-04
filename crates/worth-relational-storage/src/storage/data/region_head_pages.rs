//! `REG10` paged region heads: current rows and every per-slot head fact in
//! aligned slot pages.
//!
//! A region head member carries no rows. They live in head page members, one
//! per aligned `HEAD_PAGE_SLOTS` range of one slot domain that holds a row, an
//! adjacency entry or a live/reclaimable bit, together with that range's
//! history frontiers, adjacency kinds and kind-projection fragments. The leaf
//! records the page roster, so checkpoint custody pins every page without
//! reading one, and each roster entry carries the page's content summary: the
//! roots of its subtrees in the canonical region commitment and its bitset
//! half-words. Composing the roster rebuilds the leaf's content digest without
//! reading a page, so a local edit reseals only the pages it touches.
use serde::{Deserialize, Serialize};

use crate::durability::medium::RelationalDurableMemberLocator;
use crate::storage::data::partition_checkpoint_image::PartitionCheckpointImage;
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::substrate::digest_index::aligned::AlignedSubtree;

pub mod rows;
pub mod slot_facts;
pub mod split;

/// Slots per head page; a power of two so one page is half a bitset word.
pub const HEAD_PAGE_SLOTS: u64 = 32;
/// `log2(HEAD_PAGE_SLOTS)`: the key span of one page's commitment subtree.
pub const HEAD_PAGE_SPAN_BITS: u32 = HEAD_PAGE_SLOTS.trailing_zeros();

/// The aligned first slot of the page holding `slot`.
pub const fn page_start(slot: u64) -> u64 {
    slot - slot % HEAD_PAGE_SLOTS
}

/// The half of a bitset word that page `first_slot` owns, shifted down.
pub const fn page_half(word: u64, first_slot: u64) -> u32 {
    (word >> (first_slot % 64)) as u32
}

/// One page's share of the canonical region commitment: the roots of its
/// record subtree (and, for an entity page, its adjacency subtrees) and its
/// live and reclaimable bitset half-words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionPageContent {
    pub records: Option<AlignedSubtree>,
    pub adjacency: Option<AlignedSubtree>,
    pub reverse_adjacency: Option<AlignedSubtree>,
    pub live: u32,
    pub reclaimable: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionHeadPageRef {
    pub domain: SlotDomain,
    pub first_slot: u64,
    pub locator: RelationalDurableMemberLocator,
    /// Wire-named apart from a checkpoint root's `content` frames.
    #[serde(rename = "page_content")]
    pub content: RegionPageContent,
    pub kinds: super::super::residency::kind_commitment::KindPageCommitment,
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
        let summaries_fit = self.pages.iter().all(|page| {
            let content = &page.content;
            let fits = |subtree: &Option<AlignedSubtree>| {
                subtree.is_none_or(|subtree| subtree.fits(page.first_slot, HEAD_PAGE_SPAN_BITS))
            };
            page.kinds.fits(page.domain, page.first_slot)
                && fits(&content.records)
                && fits(&content.adjacency)
                && fits(&content.reverse_adjacency)
                && (page.domain == SlotDomain::Entity
                    || (content.adjacency.is_none() && content.reverse_adjacency.is_none()))
        });
        match (aligned, ascending, summaries_fit) {
            (true, true, true) => Ok(()),
            (false, _, _) => Err("region head page is not slot aligned"),
            (_, false, _) => Err("region head pages are not strictly ascending"),
            (_, _, false) => Err("region head page content summary lies outside its page"),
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
    pub facts: slot_facts::HeadPageSlotFacts,
}

impl RegionHeadPage {
    /// Admits a decoded page as the page `reference` names: matching geometry,
    /// rows, entries and facts only inside its range, and only its own
    /// domain's rows.
    pub fn admit_for(&self, reference: &RegionHeadPageRef) -> Result<(), Cause> {
        if self.domain != reference.domain || self.first_slot != reference.first_slot {
            return Err(Cause::Damaged);
        }
        split::admit_page(self)?;
        slot_facts::admit_facts(self)
    }
}
