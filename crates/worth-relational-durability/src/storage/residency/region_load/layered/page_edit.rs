//! Resealing one head page after a local edit. The page alone is the
//! base: its rows merge the edit's overlay rows, the record histories
//! advance from the page's stored frontiers, and the content summary is
//! recomputed at the producer's physical rows, so it is exactly the summary a
//! whole recapture would read off the region commitment. Superseded versions
//! leave the page for the history member.
use super::history_member::SupersededRows;
use super::sparse_read::{decode_image, merged_rows, page_partition};
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::{
    RecordArenaCheckpointImage, RecordArenaCheckpointKind,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::rows::{
    image_of, take_rows,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRef,
};
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionMutationJournal;
use worth_relational_storage::internal_port::storage::overlay::partition_content::head_commitment::PartitionHistoryFrontiers;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
use worth_relational_storage::internal_port::storage::residency::kind_commitment::KindPageCommitment;
use worth_relational_storage::internal_port::storage::residency::live_counts::LiveRecordCounts;

/// The region-wide inputs every page reseal shares.
pub(super) struct PageEditContext<'a> {
    pub(super) lane: &'a ReconstructionLane<'a>,
    pub(super) cold: &'a RelationalColdRegion,
    pub(super) execution: &'a worth_execution::ExecutionRequest<'a, 'a>,
    pub(super) symbols: &'a worth_relational_storage::internal_port::symbols::data::StringInterner,
    /// The producer's physical row of each slot this edit creates.
    pub(super) created: &'a BTreeMap<(SlotDomain, usize), u64>,
}

/// A resealed page, its encoded member and the versions it superseded.
pub(super) struct EditedPage {
    pub(super) reference: RegionHeadPageRef,
    pub(super) member: (
        worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
        Vec<u8>,
    ),
    /// `(producer physical row, superseded versions oldest first)`.
    pub(super) superseded: SupersededRows,
    /// The page's rows after the edit, at local rows, for derived members.
    pub(super) partition: PartitionState,
    pub(super) page: RegionHeadPage,
    pub(super) counts: [(LiveRecordCounts, usize); 2],
}

fn counts(partition: &PartitionState) -> (LiveRecordCounts, usize) {
    (
        LiveRecordCounts {
            entities: partition.entity_arena.live_bitset.count_ones(),
            relations: partition.relation_arena.live_bitset.count_ones(),
        },
        partition.entity_arena.lifecycle_counts().unavailable
            + partition.relation_arena.lifecycle_counts().unavailable,
    )
}

impl PageEditContext<'_> {
    pub(super) fn edit(
        &self,
        base: Option<&RegionHeadPage>,
        (domain, first_slot): (SlotDomain, u64),
        slots: &BTreeSet<usize>,
        overlay: &mut PartitionState,
        region_journal: &PartitionMutationJournal,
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
        let (entities, relations) = match domain {
            SlotDomain::Entity => (stored, Vec::new()),
            SlotDomain::Relation => (Vec::new(), stored),
        };
        let opening = PartitionContentCommitment::capture_head(
            lane,
            execution,
            &before,
            self.symbols,
            &PartitionHistoryFrontiers::from_arenas(entities, relations),
        )
        .map_err(content_failure)?;
        let mut after = before.clone();
        let journal = page_journal(region_journal, domain, slots);
        after
            .entity_arena
            .merge_slots_from_owned(&mut overlay.entity_arena, &journal.entity_slots);
        after
            .relation_arena
            .merge_slots_from_owned(&mut overlay.relation_arena, &journal.relation_slots);
        after.merge_adjacency_from(overlay, &journal);
        let (advanced, _) = PartitionContentCommitment::maintain(
            &after,
            self.symbols,
            (&opening, &before, &journal),
        )
        .map_err(content_failure)?;
        let (entities, relations) = advanced
            .history_frontiers(lane, execution, &after)
            .map_err(content_failure)?
            .into_arenas();
        let (frontiers, slots) = match domain {
            SlotDomain::Entity => (entities, after.entity_arena.slots.slots()),
            SlotDomain::Relation => (relations, after.relation_arena.slots.slots()),
        };
        let stored_rows = base.map_or(&[][..], |page| &page.physical);
        let physical = slots
            .iter()
            .enumerate()
            .map(|(row, slot)| {
                stored_rows
                    .get(row)
                    .or_else(|| self.created.get(&(domain, *slot as usize)))
                    .copied()
                    .ok_or(Cause::Damaged)
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(damaged)?;
        let (page, superseded) =
            self.page_image((domain, first_slot), &after, &physical, frontiers)?;
        let stored = page_partition(lane, cold, &page, execution)?;
        let content = PartitionContentCommitment::page_content_of(
            lane,
            execution,
            &stored,
            domain,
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
            domain,
            first_slot,
            locator: member.0,
            content,
            kinds: KindPageCommitment::capture_for_request(lane, &page, execution)?,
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

    /// The stored page's current rows, advanced frontiers and exact kind facts.
    fn page_image(
        &self,
        (domain, first_slot): (SlotDomain, u64),
        after: &PartitionState,
        physical: &[u64],
        frontiers: Vec<(u64, worth_relational_storage::internal_port::storage::substrate::record_arena::history_frontier::HistoryAppendFrontier)>,
    ) -> Result<(RegionHeadPage, SupersededRows), Failure> {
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
        let mut superseded = SupersededRows::default();
        let physical = match domain {
            SlotDomain::Entity => {
                split_history(&mut image.entity_arena, physical, &mut superseded.entities)
            }
            SlotDomain::Relation => split_history(
                &mut image.relation_arena,
                physical,
                &mut superseded.relations,
            ),
        }
        .map_err(damaged)?;
        let facts = super::page_kinds::capture(self.lane, after, frontiers, self.execution)?;
        Ok((
            RegionHeadPage {
                domain,
                first_slot,
                physical,
                partition: image,
                facts,
            },
            superseded,
        ))
    }
}

fn split_history<K: RecordArenaCheckpointKind>(
    arena: &mut RecordArenaCheckpointImage<K>,
    physical: &[u64],
    superseded: &mut Vec<(u64, Vec<K::MetaImage>)>,
) -> Result<Vec<u64>, Cause> {
    for (&physical_row, versions) in physical.iter().zip(&mut arena.metadata_history) {
        let current = versions.pop();
        let older = std::mem::take(versions);
        versions.extend(current);
        if !older.is_empty() {
            superseded.push((physical_row, older));
        }
    }
    let (rows, live, reclaimable) = take_rows(arena)?;
    let mut rows = rows
        .into_iter()
        .zip(physical.iter().copied())
        .collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(row, _)| row.slot);
    let (rows, rows_at): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    *arena = image_of(rows, live, reclaimable);
    Ok(rows_at)
}

fn page_journal(
    journal: &PartitionMutationJournal,
    domain: SlotDomain,
    slots: &BTreeSet<usize>,
) -> PartitionMutationJournal {
    use worth_relational_storage::internal_port::storage::overlay::partition::touched_slots::TouchedSlots;
    let in_page = |touched: &TouchedSlots| {
        touched
            .iter()
            .copied()
            .filter(|slot| slots.contains(slot))
            .collect()
    };
    match domain {
        SlotDomain::Entity => PartitionMutationJournal {
            entity_slots: in_page(&journal.entity_slots),
            adjacency_slots: in_page(&journal.adjacency_slots),
            reverse_adjacency_slots: in_page(&journal.reverse_adjacency_slots),
            ..Default::default()
        },
        SlotDomain::Relation => PartitionMutationJournal {
            relation_slots: in_page(&journal.relation_slots),
            ..Default::default()
        },
    }
}

pub(super) type TouchedPages = BTreeMap<(SlotDomain, u64), BTreeSet<usize>>;

/// The journal's record and endpoint slots, grouped by their aligned pages.
pub(super) fn touched_pages(journal: &PartitionMutationJournal) -> TouchedPages {
    use worth_relational_storage::internal_port::storage::data::region_head_pages::page_start;
    let mut pages = TouchedPages::new();
    for (domain, slots) in [
        (SlotDomain::Entity, &journal.entity_slots),
        (SlotDomain::Relation, &journal.relation_slots),
        (SlotDomain::Entity, &journal.adjacency_slots),
        (SlotDomain::Entity, &journal.reverse_adjacency_slots),
    ] {
        for &slot in slots {
            pages
                .entry((domain, page_start(slot as u64)))
                .or_default()
                .insert(slot);
        }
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
