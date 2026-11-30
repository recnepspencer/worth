//! Splitting a captured head image into pages and merging pages back.
//!
//! `split_head_image` leaves the summary image with empty arenas and no
//! adjacency; `merge_head_pages` is its exact inverse, restoring the
//! producer's physical row order. `slot_image` is the one-row image a point
//! read admits from a single page.
use std::collections::BTreeMap;

use super::rows::{bitset_words, empty_image, image_of, sparse_bitset, take_rows, ArenaImageRow};
use super::{page_start, RegionHeadPage, HEAD_PAGE_SLOTS};
use crate::identity::data::PartitionId;
use crate::storage::data::partition_checkpoint_image::{
    DurableAdjacencyEntry, PartitionCheckpointImage, RecordArenaCheckpointImage,
    RecordArenaCheckpointKind,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::residency::chunked::slot_range::SlotDomain;

/// The half-word of bitset word `word` that page `first_slot` owns.
fn page_mask(first_slot: u64) -> u64 {
    if first_slot % 64 == 0 {
        0x0000_0000_FFFF_FFFF
    } else {
        0xFFFF_FFFF_0000_0000
    }
}

/// Moves every row, adjacency entry and bit of `image` into its page.
pub fn split_head_image(
    image: &mut PartitionCheckpointImage,
) -> Result<Vec<RegionHeadPage>, Cause> {
    let mut pages = BTreeMap::<(SlotDomain, u64), PageParts>::new();
    let (entities, live, reclaimable) = take_rows(&mut image.entity_arena)?;
    distribute(
        &mut pages,
        SlotDomain::Entity,
        entities,
        &live,
        &reclaimable,
        |parts| &mut parts.entities,
    );
    let (relations, live, reclaimable) = take_rows(&mut image.relation_arena)?;
    distribute(
        &mut pages,
        SlotDomain::Relation,
        relations,
        &live,
        &reclaimable,
        |parts| &mut parts.relations,
    );
    for entry in std::mem::take(&mut image.adjacency) {
        page(&mut pages, SlotDomain::Entity, entry.slot)
            .adjacency
            .push(entry);
    }
    for entry in std::mem::take(&mut image.reverse_adjacency) {
        page(&mut pages, SlotDomain::Entity, entry.slot)
            .reverse_adjacency
            .push(entry);
    }
    let partition_id = image.partition_id;
    Ok(pages
        .into_iter()
        .map(|((domain, first_slot), parts)| parts.into_page(partition_id, domain, first_slot))
        .collect())
}

/// Restores `summary`'s rows, adjacency and bits from all of its pages.
pub fn merge_head_pages(
    summary: &mut PartitionCheckpointImage,
    pages: impl IntoIterator<Item = RegionHeadPage>,
) -> Result<(), Cause> {
    let summary_is_bare = arena_is_bare(&mut summary.entity_arena)?
        && arena_is_bare(&mut summary.relation_arena)?
        && summary.adjacency.is_empty()
        && summary.reverse_adjacency.is_empty();
    if !summary_is_bare {
        return Err(Cause::Damaged);
    }
    let mut entities = Merged::default();
    let mut relations = Merged::default();
    for mut page in pages {
        admit_page(&page)?;
        if page.partition.partition_id != summary.partition_id {
            return Err(Cause::Damaged);
        }
        let physical = std::mem::take(&mut page.physical);
        entities.absorb(&mut page.partition.entity_arena, &physical)?;
        relations.absorb(&mut page.partition.relation_arena, &physical)?;
        summary.adjacency.append(&mut page.partition.adjacency);
        summary
            .reverse_adjacency
            .append(&mut page.partition.reverse_adjacency);
    }
    summary.entity_arena = entities.into_image()?;
    summary.relation_arena = relations.into_image()?;
    Ok(())
}

/// The one-row image of `slot` from its page, or `None` when the page holds
/// no row there. Adjacency and bits of the slot come with it.
pub fn slot_image(
    mut page: RegionHeadPage,
    slot: u64,
) -> Result<Option<PartitionCheckpointImage>, Cause> {
    if page_start(slot) != page.first_slot {
        return Err(Cause::Damaged);
    }
    let partition_id = page.partition.partition_id;
    let entity_arena = one_row(&mut page.partition.entity_arena, slot)?;
    let relation_arena = one_row(&mut page.partition.relation_arena, slot)?;
    let found = !entity_arena.generations.is_empty() || !relation_arena.generations.is_empty();
    let of_slot = |entries: Vec<DurableAdjacencyEntry>| -> Vec<DurableAdjacencyEntry> {
        entries
            .into_iter()
            .filter(|entry| entry.slot == slot)
            .collect()
    };
    Ok(found.then(|| PartitionCheckpointImage {
        partition_id,
        entity_arena,
        relation_arena,
        adjacency: of_slot(std::mem::take(&mut page.partition.adjacency)),
        reverse_adjacency: of_slot(std::mem::take(&mut page.partition.reverse_adjacency)),
    }))
}

/// A page holds only its own range and domain: rows ascending inside it, one
/// physical row each, adjacency only for entity pages, bits only in its half-word.
pub(super) fn admit_page(page: &RegionHeadPage) -> Result<(), Cause> {
    let range = page.first_slot
        ..page
            .first_slot
            .checked_add(HEAD_PAGE_SLOTS)
            .ok_or(Cause::Damaged)?;
    let (own, other_is_empty) = match page.domain {
        SlotDomain::Entity => (
            arena_within(&page.partition.entity_arena, page.first_slot)?,
            image_is_empty(&page.partition.relation_arena),
        ),
        SlotDomain::Relation => (
            arena_within(&page.partition.relation_arena, page.first_slot)?,
            image_is_empty(&page.partition.entity_arena),
        ),
    };
    let adjacency_within = page
        .partition
        .adjacency
        .iter()
        .chain(&page.partition.reverse_adjacency)
        .all(|entry| range.contains(&entry.slot));
    let adjacency_allowed = matches!(page.domain, SlotDomain::Entity)
        || (page.partition.adjacency.is_empty() && page.partition.reverse_adjacency.is_empty());
    if own != page.physical.len() || !other_is_empty || !adjacency_within || !adjacency_allowed {
        return Err(Cause::Damaged);
    }
    Ok(())
}

/// The row count of a page arena whose slots ascend inside the page and
/// whose bits stay inside the page's half-word.
fn arena_within<K: RecordArenaCheckpointKind>(
    arena: &RecordArenaCheckpointImage<K>,
    first_slot: u64,
) -> Result<usize, Cause> {
    let ascending = arena.slots.windows(2).all(|pair| pair[0] < pair[1]);
    let inside = arena
        .slots
        .iter()
        .all(|slot| page_start(*slot) == first_slot);
    let word = first_slot / 64;
    let mask = page_mask(first_slot);
    let bits_inside = [&arena.live_bitset, &arena.reclaimable_bitset]
        .into_iter()
        .flat_map(bitset_words)
        .all(|(index, bits)| index == word && bits & !mask == 0);
    if !ascending || !inside || !bits_inside || arena.slots.len() != arena.generations.len() {
        return Err(Cause::Damaged);
    }
    Ok(arena.slots.len())
}

/// No rows and no bits: a summary arena or the other domain's page arena.
fn image_is_empty<K: RecordArenaCheckpointKind>(arena: &RecordArenaCheckpointImage<K>) -> bool {
    arena.generations.is_empty()
        && arena.slots.is_empty()
        && bitset_words(&arena.live_bitset).is_empty()
        && bitset_words(&arena.reclaimable_bitset).is_empty()
}

fn arena_is_bare<K: RecordArenaCheckpointKind>(
    arena: &mut RecordArenaCheckpointImage<K>,
) -> Result<bool, Cause> {
    let bare = image_is_empty(arena);
    take_rows(arena)?;
    Ok(bare)
}

fn one_row<K: RecordArenaCheckpointKind>(
    arena: &mut RecordArenaCheckpointImage<K>,
    slot: u64,
) -> Result<RecordArenaCheckpointImage<K>, Cause> {
    let (rows, live, reclaimable) = take_rows(arena)?;
    let Some(row) = rows.into_iter().find(|row| row.slot == slot) else {
        return Ok(empty_image());
    };
    let bit = 1_u64 << (slot % 64);
    let only = |bits| {
        bitset_words(&bits)
            .into_iter()
            .filter(|(index, word)| *index == slot / 64 && word & bit != 0)
            .map(|(index, _)| (index, bit))
            .collect::<Vec<_>>()
    };
    Ok(image_of(
        vec![row],
        sparse_bitset(only(live)),
        sparse_bitset(only(reclaimable)),
    ))
}

type RowsOf<K> = Vec<(u64, ArenaImageRow<K>)>;

#[derive(Default)]
struct PageParts {
    entities: RowsOf<crate::storage::data::partition_checkpoint_image::EntityCheckpointImageKind>,
    relations:
        RowsOf<crate::storage::data::partition_checkpoint_image::RelationCheckpointImageKind>,
    live: Vec<(u64, u64)>,
    reclaimable: Vec<(u64, u64)>,
    adjacency: Vec<DurableAdjacencyEntry>,
    reverse_adjacency: Vec<DurableAdjacencyEntry>,
}

impl PageParts {
    fn into_page(
        self,
        partition_id: PartitionId,
        domain: SlotDomain,
        first_slot: u64,
    ) -> RegionHeadPage {
        let (live, reclaimable) = (sparse_bitset(self.live), sparse_bitset(self.reclaimable));
        let mut physical = Vec::new();
        let mut entity_arena = empty_image();
        let mut relation_arena = empty_image();
        match domain {
            SlotDomain::Entity => {
                entity_arena = page_arena(self.entities, &mut physical, live, reclaimable);
            }
            SlotDomain::Relation => {
                relation_arena = page_arena(self.relations, &mut physical, live, reclaimable);
            }
        }
        RegionHeadPage {
            domain,
            first_slot,
            physical,
            partition: PartitionCheckpointImage {
                partition_id,
                entity_arena,
                relation_arena,
                adjacency: self.adjacency,
                reverse_adjacency: self.reverse_adjacency,
            },
            facts: Default::default(),
        }
    }
}

fn page_arena<K: RecordArenaCheckpointKind>(
    mut rows: RowsOf<K>,
    physical: &mut Vec<u64>,
    live: crate::storage::data::partition_checkpoint_image::DurableBitSet,
    reclaimable: crate::storage::data::partition_checkpoint_image::DurableBitSet,
) -> RecordArenaCheckpointImage<K> {
    rows.sort_unstable_by_key(|(_, row)| row.slot);
    physical.extend(rows.iter().map(|(index, _)| *index));
    image_of(
        rows.into_iter().map(|(_, row)| row).collect(),
        live,
        reclaimable,
    )
}

fn page(
    pages: &mut BTreeMap<(SlotDomain, u64), PageParts>,
    domain: SlotDomain,
    slot: u64,
) -> &mut PageParts {
    pages.entry((domain, page_start(slot))).or_default()
}

fn distribute<K: RecordArenaCheckpointKind>(
    pages: &mut BTreeMap<(SlotDomain, u64), PageParts>,
    domain: SlotDomain,
    rows: Vec<ArenaImageRow<K>>,
    live: &crate::storage::data::partition_checkpoint_image::DurableBitSet,
    reclaimable: &crate::storage::data::partition_checkpoint_image::DurableBitSet,
    rows_of: impl Fn(&mut PageParts) -> &mut RowsOf<K>,
) {
    for (physical, row) in rows.into_iter().enumerate() {
        rows_of(page(pages, domain, row.slot)).push((physical as u64, row));
    }
    for (bits, reclaim) in [(live, false), (reclaimable, true)] {
        for (word, value) in bitset_words(bits) {
            for first_slot in [word * 64, word * 64 + HEAD_PAGE_SLOTS] {
                let masked = value & page_mask(first_slot);
                if masked != 0 {
                    let parts = page(pages, domain, first_slot);
                    let target = if reclaim {
                        &mut parts.reclaimable
                    } else {
                        &mut parts.live
                    };
                    target.push((word, masked));
                }
            }
        }
    }
}

/// Rows of one domain gathered from every page, keyed by physical row.
struct Merged<K: RecordArenaCheckpointKind> {
    rows: BTreeMap<u64, ArenaImageRow<K>>,
    live: BTreeMap<u64, u64>,
    reclaimable: BTreeMap<u64, u64>,
}

impl<K: RecordArenaCheckpointKind> Default for Merged<K> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            live: BTreeMap::new(),
            reclaimable: BTreeMap::new(),
        }
    }
}

impl<K: RecordArenaCheckpointKind> Merged<K> {
    fn absorb(
        &mut self,
        arena: &mut RecordArenaCheckpointImage<K>,
        physical: &[u64],
    ) -> Result<(), Cause> {
        let (rows, live, reclaimable) = take_rows(arena)?;
        if !rows.is_empty() && rows.len() != physical.len() {
            return Err(Cause::Damaged);
        }
        for (row, index) in rows.into_iter().zip(physical) {
            if self.rows.insert(*index, row).is_some() {
                return Err(Cause::Damaged);
            }
        }
        for (target, bits) in [(&mut self.live, live), (&mut self.reclaimable, reclaimable)] {
            for (word, value) in bitset_words(&bits) {
                *target.entry(word).or_default() |= value;
            }
        }
        Ok(())
    }

    fn into_image(self) -> Result<RecordArenaCheckpointImage<K>, Cause> {
        let contiguous = self.rows.keys().copied().eq(0..self.rows.len() as u64);
        if !contiguous {
            return Err(Cause::Damaged);
        }
        Ok(image_of(
            self.rows.into_values().collect(),
            sparse_bitset(self.live.into_iter().collect()),
            sparse_bitset(self.reclaimable.into_iter().collect()),
        ))
    }
}
