//! Resealing one entity head page after a local edit. The page alone is the
//! base: its rows merge the edit's overlay rows, the record histories
//! advance from the page's stored frontiers, and the content summary is
//! recomputed at the producer's physical rows, so it is exactly the summary a
//! whole recapture would read off the region commitment. Superseded versions
//! leave the page for the history member.
use super::sparse_read::{decode_image, merged_rows, page_partition};
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::VersionedEntityMetadataImage;
use worth_relational_storage::internal_port::storage::data::region_head_pages::rows::{
    image_of, take_rows,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::HeadPageSlotFacts;
use worth_relational_storage::internal_port::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRef,
};
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionMutationJournal;
use worth_relational_storage::internal_port::storage::overlay::partition_content::head_commitment::PartitionHistoryFrontiers;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;

/// The region-wide inputs every page reseal shares.
pub(super) struct PageEditContext<'a> {
    pub(super) lane: &'a ReconstructionLane<'a>,
    pub(super) cold: &'a RelationalColdRegion,
    pub(super) execution: &'a worth_execution::ExecutionRequest<'a, 'a>,
    pub(super) symbols: &'a worth_relational_storage::internal_port::symbols::data::StringInterner,
    /// The producer's physical row of each slot this edit creates.
    pub(super) created: &'a BTreeMap<usize, u64>,
}

/// A resealed page, its encoded member and the versions it superseded.
pub(super) struct EditedPage {
    pub(super) reference: RegionHeadPageRef,
    pub(super) member: (
        worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
        Vec<u8>,
    ),
    /// `(producer physical row, superseded versions oldest first)`.
    pub(super) superseded: Vec<(u64, Vec<VersionedEntityMetadataImage>)>,
    /// The page's rows after the edit, at local rows, for derived members.
    pub(super) partition: PartitionState,
    /// The stored page image after the edit.
    pub(super) page: RegionHeadPage,
    /// `(live, materialization-unavailable)` rows before and after the edit.
    pub(super) counts: [(usize, usize); 2],
}

/// The live and materialization-unavailable entity rows of a page image.
fn counts(partition: &PartitionState) -> (usize, usize) {
    (
        partition.entity_arena.live_bitset.count_ones(),
        partition.entity_arena.lifecycle_counts().unavailable,
    )
}

impl PageEditContext<'_> {
    /// Reseals the entity page at `first_slot` (`base` absent for a page the
    /// roster does not name yet) with `slots` taken from `overlay`.
    pub(super) fn edit(
        &self,
        base: Option<&RegionHeadPage>,
        first_slot: u64,
        slots: &[usize],
        overlay: &mut PartitionState,
        adjacency: &PartitionMutationJournal,
    ) -> Result<EditedPage, Failure> {
        let (lane, cold, execution) = (self.lane, self.cold, self.execution);
        let content_failure = |cause| funding::content(cause, cold.partition_id);
        let damaged = |cause| Failure::from(unavailable(cold, cause));
        let before = match base {
            Some(page) => page_partition(lane, cold, page, execution)?,
            None => decode_image(
                lane,
                cold,
                merged_rows(cold.partition_id, std::iter::empty()).map_err(damaged)?,
                execution,
            )?,
        };
        super::sparse_read::demand_symbols(lane, cold, &before, execution)?;
        let stored = base.map_or_else(Vec::new, |page| page.facts.frontiers.clone());
        let opening = PartitionContentCommitment::capture_head(
            lane,
            execution,
            &before,
            self.symbols,
            &PartitionHistoryFrontiers::from_arenas(stored, Vec::new()),
        )
        .map_err(content_failure)?;
        let mut after = before.clone();
        after
            .entity_arena
            .merge_slots_from_owned(&mut overlay.entity_arena, slots.iter());
        // An edited entity's adjacency sets merge too; they may only appear or
        // vanish empty, so no kind projection changes (checked below).
        let in_page = |touched: &worth_relational_storage::internal_port::storage::overlay::partition::touched_slots::TouchedSlots| {
            touched.iter().copied().filter(|slot| slots.contains(slot)).collect()
        };
        let journal = PartitionMutationJournal {
            entity_slots: slots.iter().copied().collect(),
            adjacency_slots: in_page(&adjacency.adjacency_slots),
            reverse_adjacency_slots: in_page(&adjacency.reverse_adjacency_slots),
            ..Default::default()
        };
        after.merge_adjacency_from(overlay, &journal);
        // A journaled adjacency set may only appear or vanish holding no
        // relation, so no kind projection or membership changes.
        let empty = |table: &worth_relational_storage::internal_port::storage::partition::sparse_adjacency_table::SparseAdjacencyTable,
                     touched: &worth_relational_storage::internal_port::storage::overlay::partition::touched_slots::TouchedSlots| {
            touched
                .iter()
                .all(|slot| table.get(*slot).is_none_or(|set| set.current_ids().is_empty()))
        };
        if !(empty(&before.adjacency, &journal.adjacency_slots)
            && empty(&after.adjacency, &journal.adjacency_slots)
            && empty(&before.reverse_adjacency, &journal.reverse_adjacency_slots)
            && empty(&after.reverse_adjacency, &journal.reverse_adjacency_slots))
        {
            return Err(damaged(Cause::MemoryExhausted));
        }
        // Record histories advance from the page's frontiers; the record
        // digests of this local image are not the producer's and are unused.
        let (advanced, _) = PartitionContentCommitment::maintain(
            &after,
            self.symbols,
            (&opening, &before, &journal),
        )
        .map_err(content_failure)?;
        let (frontiers, _) = advanced
            .history_frontiers(lane, execution, &after)
            .map_err(content_failure)?
            .into_arenas();
        let stored_rows = base.map_or(&[][..], |page| &page.physical);
        let physical = (0..after.entity_arena.slot_count())
            .map(|row| match stored_rows.get(row) {
                Some(producer) => Ok(*producer),
                None => self
                    .created
                    .get(&(after.entity_arena.slots.slots()[row] as usize))
                    .copied()
                    .ok_or(Cause::Damaged),
            })
            .collect::<Result<Vec<u64>, Cause>>()
            .map_err(damaged)?;
        let (page, superseded) =
            self.page_image(base, first_slot, &journal, &after, &physical, frontiers)?;
        // The summary is computed from the stored page alone, exactly as a
        // reader verifies it: current versions under their advanced frontiers.
        let stored = page_partition(lane, cold, &page, execution)?;
        let content = PartitionContentCommitment::page_content_of(
            lane,
            execution,
            &stored,
            SlotDomain::Entity,
            first_slot,
            &page.physical,
            &page.facts.frontiers,
            self.symbols,
        )
        .map_err(content_failure)?;
        let member = RelationalRegionImage::encode(
            lane,
            &mut |_, _| Ok(()),
            cold.partition_id,
            cold.schema_carrier_digest,
            RelationalRegionImageKind::HeadPage,
            &page,
        )
        .map_err(damaged)?;
        funding::work(execution, member.1.len() as u64)?;
        let reference = RegionHeadPageRef {
            domain: SlotDomain::Entity,
            first_slot,
            locator: member.0,
            content,
        };
        page.admit_for(&reference).map_err(damaged)?;
        Ok(EditedPage {
            reference,
            member,
            superseded,
            counts: [counts(&before), counts(&after)],
            partition: after,
            page,
        })
    }

    /// The stored page: current versions only, rows ascending by slot, the
    /// advanced frontiers and the base page's unchanged kind facts.
    fn page_image(
        &self,
        base: Option<&RegionHeadPage>,
        first_slot: u64,
        journal: &PartitionMutationJournal,
        after: &PartitionState,
        physical: &[u64],
        frontiers: Vec<(u64, worth_relational_storage::internal_port::storage::substrate::record_arena::history_frontier::HistoryAppendFrontier)>,
    ) -> Result<
        (
            RegionHeadPage,
            Vec<(u64, Vec<VersionedEntityMetadataImage>)>,
        ),
        Failure,
    > {
        let cold = self.cold;
        let damaged = |cause| Failure::from(unavailable(cold, cause));
        let contracts = contracts(cold).map_err(damaged)?;
        let mut snapshot = after.clone();
        snapshot.clear_runtime_pin_counters();
        let mut image = partition_to_image_with_contracts(
            self.lane,
            snapshot,
            cold.schema.aspect_plans(),
            &contracts,
        )
        .map_err(|_| damaged(Cause::Damaged))?;
        let mut superseded = Vec::new();
        for (row, versions) in image.entity_arena.metadata_history.iter_mut().enumerate() {
            let current = versions.pop();
            let older = std::mem::take(versions);
            versions.extend(current);
            if !older.is_empty() {
                superseded.push((physical[row], older));
            }
        }
        let (rows, live, reclaimable) = take_rows(&mut image.entity_arena).map_err(damaged)?;
        let mut rows = rows
            .into_iter()
            .zip(physical.iter().copied())
            .collect::<Vec<_>>();
        rows.sort_unstable_by_key(|(row, _)| row.slot);
        let physical = rows.iter().map(|(_, producer)| *producer).collect();
        image.entity_arena = image_of(
            rows.into_iter().map(|(row, _)| row).collect(),
            live,
            reclaimable,
        );
        let mut facts = base.map_or_else(HeadPageSlotFacts::default, |page| page.facts.clone());
        // A journaled (relation-free) adjacency set's kind facts follow it
        // exactly as a whole capture lists them; every other fact carries.
        for (table, touched, kinds) in [
            (
                &after.adjacency,
                &journal.adjacency_slots,
                &mut facts.adjacency_kinds,
            ),
            (
                &after.reverse_adjacency,
                &journal.reverse_adjacency_slots,
                &mut facts.reverse_adjacency_kinds,
            ),
        ] {
            kinds.retain(|entry| !touched.contains(&(entry.slot as usize)));
            kinds.extend(
                touched
                    .iter()
                    .filter(|slot| table.get(**slot).is_some())
                    .map(|slot| RegionAdjacencyKinds {
                        slot: *slot as u64,
                        kinds: Vec::new(),
                    }),
            );
            kinds.sort_unstable_by_key(|entry| entry.slot);
        }
        let page = RegionHeadPage {
            domain: SlotDomain::Entity,
            first_slot,
            physical,
            partition: image,
            facts: HeadPageSlotFacts { frontiers, ..facts },
        };
        Ok((page, superseded))
    }
}

/// The entity pages a journal touches, each with its slots ascending.
pub(super) fn touched_pages(slots: impl IntoIterator<Item = usize>) -> BTreeMap<u64, Vec<usize>> {
    let mut pages = BTreeMap::<u64, Vec<usize>>::new();
    for slot in slots {
        let first =
            worth_relational_storage::internal_port::storage::data::region_head_pages::page_start(
                slot as u64,
            );
        pages.entry(first).or_default().push(slot);
    }
    pages
}

/// The roster with `edited` pages replacing (or joining) their entries.
pub(super) fn edited_roster(
    roster: &worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPageRoster,
    edited: impl IntoIterator<Item = RegionHeadPageRef>,
) -> worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPageRoster
{
    let mut pages = roster
        .pages
        .iter()
        .map(|page| ((page.domain, page.first_slot), *page))
        .collect::<BTreeMap<_, _>>();
    for page in edited {
        pages.insert((page.domain, page.first_slot), page);
    }
    worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPageRoster {
        pages: pages.into_values().collect(),
    }
}
