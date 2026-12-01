//! Layered publication of a local entity edit over a cold region: reseal the
//! touched head pages, re-roster the summary, extend the history member,
//! reseal the touched chunk and (when live membership changes) the record
//! directory, all in memory; every other member of the base carries.
use super::page_edit::{edited_roster, touched_pages, PageEditContext};
use super::source::{LayeredColdSource, OverlayMember};
use super::sparse_read::{decode_image, decode_payload, merged_rows, read_page};
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPage;
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionMutationJournal;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
use worth_relational_storage::internal_port::storage::residency::content_capture::RegionContentFailure;
use worth_relational_storage::internal_port::storage::residency::layered_region::{
    LayeredEdit, LayeredRegion,
};
use worth_relational_storage::internal_port::storage::residency::live_counts::LiveRecordCounts;
use worth_relational_storage::internal_port::storage::residency::working_set::{
    ResidencyPoolKind, WorkingSetAccountant,
};

type Source = Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>;
type Locator =
    worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;
/// The touched pages, decoded for publication only.
type Decoded = BTreeMap<(SlotDomain, u64), RegionHeadPage>;

/// The member limit layered reads use; each member is still read under the
/// request's funding and never beyond its recorded length.
const MEMBER_LIMIT: u64 = 1 << 30;

pub(in super::super) fn publish(
    cold: &RelationalColdRegion,
    source: &Source,
    edit: LayeredEdit<'_>,
    pool: (&Arc<WorkingSetAccountant>, ResidencyPoolKind),
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<LayeredRegion, RegionContentFailure> {
    let storage = |cause| RegionContentFailure::Storage(unavailable(cold, cause));
    let journal = edit.journal;
    // A graph or relation edit changes kind projections a sparse base cannot
    // recompute: it needs the whole region, which this budget cannot admit.
    let entity_only = |touched: &worth_relational_storage::internal_port::storage::overlay::partition::touched_slots::TouchedSlots| {
        touched.iter().all(|slot| journal.entity_slots.contains(slot))
    };
    if !journal.relation_slots.is_empty()
        || !entity_only(&journal.adjacency_slots)
        || !entity_only(&journal.reverse_adjacency_slots)
    {
        return Err(storage(Cause::MemoryExhausted));
    }
    ReconstructionLane::enter_reconstruction(|lane| {
        let (_contract_memory, contract_bound) =
            funding::contracts(cold.schema.as_ref(), execution)?;
        let touched = touched_pages(journal.entity_slots.iter().copied());
        let mut pages = Decoded::new();
        for &first in touched.keys() {
            if let Some(reference) = cold.head_pages.page_for(SlotDomain::Entity, first) {
                let page = match edit.sparse.pages.get(&(SlotDomain::Entity, first)) {
                    Some(payload) => decode_payload(cold, payload, reference)?,
                    None => {
                        read_page(
                            lane,
                            cold,
                            source,
                            reference,
                            contract_bound,
                            execution,
                            MEMBER_LIMIT,
                        )?
                        .0
                    }
                };
                pages.insert((SlotDomain::Entity, first), page);
            }
        }
        let created = created_rows(cold, &pages, journal);
        let requirements =
            worth_relational_storage::internal_port::storage::residency::required_symbols::CapturedSymbolRequirements::capture_for_request(
                lane, edit.overlay, false, execution,
            )?;
        if let Some(required) = requirements.get(false) {
            edit.symbols
                .demand_symbol_ids(execution, required.ids.iter().copied())?;
        }
        let symbols = edit.symbols.interner_snapshot();
        let previous = source
            .as_layered()
            .and_then(|layered| layered.downcast_ref::<LayeredColdSource>());
        let context = PageEditContext {
            lane,
            cold,
            execution,
            symbols: &symbols,
            created: &created,
        };
        let mut overlay = edit.overlay.clone();
        let mut edited = Vec::new();
        for (first, slots) in &touched {
            let base = pages.get(&(SlotDomain::Entity, *first));
            edited.push(context.edit(base, *first, slots, &mut overlay, journal)?);
        }
        let roster = edited_roster(&cold.head_pages, edited.iter().map(|page| page.reference));
        roster.validate().map_err(|_| storage(Cause::Damaged))?;
        let content_digest = worth_relational_storage::internal_port::storage::overlay::partition_content::page_content::roster_digest(cold.partition_id, &roster)
            .map_err(|cause| funding::content(cause, cold.partition_id))?;
        let mut summary: RegionHeadImage =
            rmp_serde::from_slice(&edit.sparse.summary).map_err(|_| storage(Cause::Damaged))?;
        summary.head_pages = roster.clone();
        let summary = RelationalRegionImage::encode(
            lane,
            &mut |_, _| Ok(()),
            cold.partition_id,
            cold.schema_carrier_digest,
            RelationalRegionImageKind::Head,
            &summary,
        )
        .map_err(storage)?;
        let superseded = edited
            .iter_mut()
            .flat_map(|page| std::mem::take(&mut page.superseded))
            .collect();
        let history = super::history_member::edit(
            lane,
            cold,
            source,
            superseded,
            created.len(),
            previous
                .and_then(|previous| previous.entry(cold.history))
                .as_ref(),
            execution,
            MEMBER_LIMIT,
        )?;
        let heads = super::chunk_reseal::edited_heads(&edited).map_err(storage)?;
        let (chunks, chunk_members) =
            super::chunk_reseal::reseal(&cold.chunks, source, pool, heads, previous, MEMBER_LIMIT)
                .map_err(storage)?;
        let storage_cause = |cause| RegionContentFailure::Storage(unavailable(cold, cause));
        let before = decode_image(
            lane,
            cold,
            merged_rows(cold.partition_id, pages.values()).map_err(storage_cause)?,
            execution,
        )?;
        let after = decode_image(
            lane,
            cold,
            merged_rows(cold.partition_id, edited.iter().map(|page| &page.page))
                .map_err(storage_cause)?,
            execution,
        )?;
        let (directory, root_directory, directory_members) =
            membership(lane, cold, &edit, &before, &after, execution)?;
        let counted = |index: usize| {
            edited
                .iter()
                .fold((0_usize, 0_usize), |(live, unavailable), page| {
                    (
                        live + page.counts[index].0,
                        unavailable + page.counts[index].1,
                    )
                })
        };
        let ((live_before, unavailable_before), (live_after, unavailable_after)) =
            (counted(0), counted(1));
        let live_counts = LiveRecordCounts {
            entities: (cold.live_counts.entities + live_after)
                .checked_sub(live_before)
                .ok_or_else(|| storage(Cause::IntegrityMismatch))?,
            relations: cold.live_counts.relations,
        };
        let unavailable_records = (cold.unavailable_records + unavailable_after)
            .checked_sub(unavailable_before)
            .ok_or_else(|| storage(Cause::IntegrityMismatch))?;
        let history_locator = history.member.0;
        let mut encoded = vec![summary.clone()];
        encoded.extend(edited.iter().map(|page| page.member.clone()));
        encoded.extend(directory_members);
        let mut layered = RelationalColdRegion {
            source: None,
            head: summary.0,
            head_pages: Arc::new(roster),
            history: history_locator,
            history_members: history.directory,
            content_digest,
            directory,
            live_counts,
            entity_slots: cold.entity_slots + created.len(),
            unavailable_records,
            chunks: Arc::new(chunks),
            ..cold.clone()
        };
        let mut derived = chunk_members;
        derived.push(history.member);
        let source = overlay_source(source, &layered, encoded, derived);
        layered.source = Some(source.clone());
        Ok(LayeredRegion {
            cold: layered,
            custody: source,
            directory: root_directory,
            content_values_hashed: edited.len() as u64,
            edited: [before, after],
        })
    })
}

/// The producer's physical row of each slot this edit creates: new rows
/// append in ascending slot order after the region's existing rows.
fn created_rows(
    cold: &RelationalColdRegion,
    pages: &Decoded,
    journal: &PartitionMutationJournal,
) -> BTreeMap<usize, u64> {
    let stored = |slot: usize| {
        let first =
            worth_relational_storage::internal_port::storage::data::region_head_pages::page_start(
                slot as u64,
            );
        pages
            .get(&(SlotDomain::Entity, first))
            .is_some_and(|page| page.partition.entity_arena.slots.contains(&(slot as u64)))
    };
    journal
        .entity_slots
        .iter()
        .copied()
        .filter(|slot| !stored(*slot))
        .enumerate()
        .map(|(rank, slot)| (slot, (cold.entity_slots + rank) as u64))
        .collect()
}

type Membership = (
    Arc<worth_relational_storage::internal_port::storage::data::record_directory_pages::PagedRecordDirectory>,
    Option<Arc<worth_relational_storage::internal_port::storage::residency::record_directory::RegionRecordDirectory>>,
    Vec<(Locator, Vec<u8>)>,
);

/// The record directory after the edit: unchanged (and carried) unless a
/// touched slot's live membership changed, in which case the root's
/// directory is maintained over the touched pages and resealed.
fn membership(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    edit: &LayeredEdit<'_>,
    before: &PartitionState,
    after: &PartitionState,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Membership, RegionContentFailure> {
    let key = |partition: &PartitionState, slot: usize| {
        let arena = &partition.entity_arena;
        (arena.live_bitset.count_ones_in_range(slot, slot + 1) == 1).then(|| {
            arena
                .get_slot(slot)
                .map(|row| (row.kind_id(), row.generation()))
        })
    };
    let changed = edit
        .journal
        .entity_slots
        .iter()
        .any(|&slot| key(before, slot) != key(after, slot));
    if !changed {
        return Ok((cold.directory.clone(), None, Vec::new()));
    }
    let directory = worth_relational_storage::internal_port::storage::residency::record_directory::RegionRecordDirectory::updated(
        execution,
        edit.directory,
        before,
        after,
        edit.journal,
        None,
    )
    .map_err(|error| error.into_content_failure(cold.partition_id))?;
    let sealed = directory
        .seal(lane, execution)
        .map_err(|error| error.into_content_failure(cold.partition_id))?;
    let durable = cold
        .directory
        .pages
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    let members = sealed
        .members
        .into_iter()
        .filter(|(locator, _)| !durable.contains(locator))
        .collect();
    Ok((sealed.descriptor, Some(directory), members))
}

/// The layered source of `layered`: its newly encoded members and chunk
/// recipes, plus every member it still names that the base's own overlay
/// holds (recipes stay recipes), over the durable source: layers never chain.
fn overlay_source(
    source: &Source,
    layered: &RelationalColdRegion,
    encoded: Vec<(Locator, Vec<u8>)>,
    chunks: Vec<(Locator, OverlayMember)>,
) -> Arc<LayeredColdSource> {
    let mut overlay = BTreeMap::new();
    let mut named = layered.history_members.members(layered.history);
    named.extend(layered.leaf().leaf_members());
    let previous = source
        .as_layered()
        .and_then(|layered| layered.downcast_ref::<LayeredColdSource>());
    for member in named {
        if let Some(entry) = previous.and_then(|previous| previous.entry(member)) {
            overlay.insert(member, entry);
        }
    }
    for (locator, bytes) in encoded {
        overlay.insert(
            locator,
            OverlayMember::Bytes(Arc::new(bytes.into_boxed_slice())),
        );
    }
    overlay.extend(chunks);
    let durable = source.durable_base().unwrap_or_else(|| source.clone());
    LayeredColdSource::new(durable, overlay)
}
