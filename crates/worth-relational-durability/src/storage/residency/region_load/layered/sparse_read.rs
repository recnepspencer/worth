//! Sparse custody reads: the summary member and the head pages holding the
//! rows an edit reads, each read under the member limit, preflighted before
//! Serde allocates and admitted only when its rows recompute the content
//! summary its leaf roster records. Only the demanded rows are decoded and
//! kept (a decoded page is several times its encoding); the verified page
//! payloads stay for publication.
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::PartitionCheckpointImage;
use worth_relational_storage::internal_port::storage::data::region_head_pages::rows::{
    bitset_words, empty_image, image_of, sparse_bitset, take_rows,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::merge_facts;
use worth_relational_storage::internal_port::storage::data::region_head_pages::split::slot_image;
use worth_relational_storage::internal_port::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRef,
};
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
use worth_relational_storage::internal_port::storage::residency::sparse_lease::SparseRegionImage;

type Source = Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>;
/// Decoded one-row pages by `(domain, slot)`.
pub(super) type Pages = BTreeMap<(SlotDomain, u64), Arc<RegionHeadPage>>;

pub(in super::super) fn read(
    cold: &RelationalColdRegion,
    source: &Source,
    base: Option<&SparseRegionImage>,
    rows: &[(SlotDomain, u64)],
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<SparseRegionImage, Failure> {
    ReconstructionLane::enter_reconstruction(|lane| {
        let (_contract_memory, contract_bound) =
            funding::contracts(cold.schema.as_ref(), execution)?;
        let summary: Arc<[u8]> = match base {
            Some(base) => base.summary.clone(),
            None => {
                let bytes = read_member(cold, source, cold.head, execution, limit)?;
                Arc::from(paged_head::frame(
                    lane,
                    cold,
                    &bytes,
                    cold.head,
                    RelationalRegionImageKind::Head,
                )?)
            }
        };
        let mut pages = base.map(|base| base.pages.clone()).unwrap_or_default();
        let mut decoded = base.map(|base| base.rows.clone()).unwrap_or_default();
        let mut open: Option<((SlotDomain, u64), RegionHeadPage)> = None;
        let mut wanted = rows.to_vec();
        wanted.sort_unstable();
        for (domain, slot) in wanted {
            let Some(reference) = cold.head_pages.page_for(domain, slot) else {
                continue;
            };
            let key = (reference.domain, reference.first_slot);
            if decoded.contains_key(&(domain, slot)) {
                continue;
            }
            if open.as_ref().is_none_or(|(open, _)| *open != key) {
                let page = match pages.get(&key) {
                    Some(payload) => decode_payload(cold, payload, reference)?,
                    None => {
                        let (page, payload) = read_page(
                            lane,
                            cold,
                            source,
                            reference,
                            contract_bound,
                            execution,
                            limit,
                        )?;
                        pages.insert(key, payload);
                        page
                    }
                };
                open = Some((key, page));
            }
            let page = &open.as_ref().expect("the slot's page is open").1;
            decoded.insert(
                (domain, slot),
                Arc::new(row_page(page, slot).map_err(|cause| unavailable(cold, cause))?),
            );
        }
        let summary_image: RegionHeadImage =
            rmp_serde::from_slice(&summary).map_err(|_| unavailable(cold, Cause::Damaged))?;
        if summary_image.head_pages != *cold.head_pages {
            return Err(unavailable(cold, Cause::IntegrityMismatch).into());
        }
        let partition = sparse_partition(lane, cold, summary_image, &decoded, execution)?;
        let requirements =
            worth_relational_storage::internal_port::storage::residency::required_symbols::CapturedSymbolRequirements::capture_for_request(
                lane, &partition, false, execution,
            )?;
        let required_symbols = requirements
            .get(false)
            .map(|collected| collected.ids.iter().copied().collect::<Vec<_>>())
            .unwrap_or_default();
        cold.symbols
            .demand_symbol_ids(execution, required_symbols.iter().copied())?;
        Ok(SparseRegionImage {
            partition,
            rows: decoded,
            pages,
            summary,
            required_symbols,
            _memory: None,
        })
    })
}

/// `slot`'s row, adjacency, bits and facts as a one-row page of `page`.
fn row_page(page: &RegionHeadPage, slot: u64) -> Result<RegionHeadPage, Cause> {
    let rows = match page.domain {
        SlotDomain::Entity => &page.partition.entity_arena.slots,
        SlotDomain::Relation => &page.partition.relation_arena.slots,
    };
    let physical = rows
        .iter()
        .position(|row| *row == slot)
        .map(|index| page.physical[index])
        .into_iter()
        .collect();
    let partition = slot_image(page.clone(), slot)?.map_or_else(
        || merged_rows(page.partition.partition_id, std::iter::empty()),
        Ok,
    )?;
    Ok(RegionHeadPage {
        domain: page.domain,
        first_slot: page.first_slot,
        physical,
        partition,
        facts: worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::facts_of_slot(&page.facts, slot),
    })
}

/// Decodes a payload this custody already verified as `reference`'s page.
pub(super) fn decode_payload(
    cold: &RelationalColdRegion,
    payload: &[u8],
    reference: &RegionHeadPageRef,
) -> Result<RegionHeadPage, Failure> {
    let page: RegionHeadPage =
        rmp_serde::from_slice(payload).map_err(|_| unavailable(cold, Cause::Damaged))?;
    page.admit_for(reference)
        .map_err(|cause| unavailable(cold, cause))?;
    Ok(page)
}
/// One member's bytes under the member limit and the request's funding.
pub(super) fn read_member(
    cold: &RelationalColdRegion,
    source: &Source,
    locator: worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    check_member_limit(locator.length, limit).map_err(|cause| unavailable(cold, cause))?;
    let _read = funding::Funding::reserve(
        funding::vector::<u8>(usize::try_from(locator.length).map_err(|_| funding::overflow())?)?,
        execution,
    )?;
    funding::work(execution, locator.length)?;
    source.observe_region_member_read(locator);
    source
        .read_member(locator, limit)
        .map_err(|cause| unavailable(cold, cause).into())
}

/// Reads, preflights and decodes the page `reference` names, then admits it
/// only when its own rows recompute the roster's content summary for it.
pub(super) fn read_page(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    source: &Source,
    reference: &RegionHeadPageRef,
    contract_bound: u64,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<(RegionHeadPage, Arc<[u8]>), Failure> {
    let bytes = read_member(cold, source, reference.locator, execution, limit)?;
    let payload = paged_head::frame(
        lane,
        cold,
        &bytes,
        reference.locator,
        RelationalRegionImageKind::HeadPage,
    )?;
    let quote = funding::region_image::head_page(funding::Raw(payload), contract_bound, execution)
        .map_err(|cause| funding::at_region(cause, cold.partition_id))?;
    funding::work(execution, payload.len() as u64)?;
    let _memory = funding::MaterializationFunding::admit(quote, execution)?;
    let page: RegionHeadPage =
        rmp_serde::from_slice(payload).map_err(|_| unavailable(cold, Cause::Damaged))?;
    if page.partition.partition_id != cold.partition_id {
        return Err(unavailable(cold, Cause::Damaged).into());
    }
    page.admit_for(reference)
        .map_err(|cause| unavailable(cold, cause))?;
    admit_page_content(lane, cold, &page, reference, execution)?;
    Ok((page, Arc::from(payload)))
}

/// Admits `page` only when its own rows recompute the content summary the
/// roster records for `reference`: a page whose locator matches its bytes
/// still refuses when paired with another page's summary.
pub(in super::super) fn admit_page_content(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    page: &RegionHeadPage,
    reference: &RegionHeadPageRef,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    let partition = page_partition(lane, cold, page, execution)?;
    demand_symbols(lane, cold, &partition, execution)?;
    let symbols = cold.symbols.interner_snapshot();
    let content = PartitionContentCommitment::page_content_of(
        lane,
        execution,
        &partition,
        page.domain,
        page.first_slot,
        &page.physical,
        &page.facts.frontiers,
        &symbols,
    )
    .map_err(|cause| funding::content(cause, cold.partition_id))?;
    let kinds = worth_relational_storage::internal_port::storage::residency::kind_commitment::KindPageCommitment::capture_for_request(
        lane, page, execution,
    )?;
    if content != reference.content || kinds != reference.kinds {
        return Err(unavailable(cold, Cause::IntegrityMismatch).into());
    }
    Ok(())
}

/// Admits the symbols `partition`'s rows name, so their text resolves.
pub(super) fn demand_symbols(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    partition: &PartitionState,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    let requirements =
        worth_relational_storage::internal_port::storage::residency::required_symbols::CapturedSymbolRequirements::capture_for_request(
            lane, partition, false, execution,
        )?;
    match requirements.get(false) {
        Some(required) => cold
            .symbols
            .demand_symbol_ids(execution, required.ids.iter().copied())
            .map_err(Failure::from),
        None => Ok(()),
    }
}

/// The partial partition holding exactly `page`'s rows, at local rows.
pub(super) fn page_partition(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    page: &RegionHeadPage,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<PartitionState, Failure> {
    let image = merged_rows(cold.partition_id, std::iter::once(page))
        .map_err(|cause| unavailable(cold, cause))?;
    let mut partition = decode_image(lane, cold, image, execution)?;
    install_page_kinds(
        lane,
        &mut partition,
        &page.facts.kind_projection,
        &page.facts.history_kind_projection,
        execution,
    )?;
    Ok(partition)
}

/// Decodes a partial checkpoint image under the region's aspect contracts.
pub(super) fn decode_image(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    image: PartitionCheckpointImage,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<PartitionState, Failure> {
    let contracts = contracts(cold).map_err(|cause| unavailable(cold, cause))?;
    let partition = partition_from_image_for_request(
        lane,
        image,
        cold.schema.aspect_plans(),
        &contracts,
        execution,
    )
    .map_err(|cause| owned_partition::image_failure(cause, cold.partition_id))?;
    worth_relational_branch::internal_port::history::data::required_output_positions::presence::admission::validate(
        execution,
        &partition,
        cold.schema.registry(),
    )?;
    Ok(partition)
}

/// The rows, adjacency entries and bits of `pages`, appended page by page.
pub(super) fn merged_rows<'p>(
    partition_id: worth_relational_contracts::internal_port::identity::data::primitives::PartitionId,
    pages: impl IntoIterator<Item = &'p RegionHeadPage>,
) -> Result<PartitionCheckpointImage, Cause> {
    let mut entities = (Vec::new(), BTreeMap::new(), BTreeMap::new());
    let mut relations = (Vec::new(), BTreeMap::new(), BTreeMap::new());
    let mut image = PartitionCheckpointImage {
        partition_id,
        entity_arena: empty_image(),
        relation_arena: empty_image(),
        adjacency: Vec::new(),
        reverse_adjacency: Vec::new(),
    };
    for page in pages {
        let mut partition = page.partition.clone();
        let (rows, live, reclaimable) = take_rows(&mut partition.entity_arena)?;
        absorb(&mut entities, rows, &live, &reclaimable);
        let (rows, live, reclaimable) = take_rows(&mut partition.relation_arena)?;
        absorb(&mut relations, rows, &live, &reclaimable);
        image.adjacency.append(&mut partition.adjacency);
        image
            .reverse_adjacency
            .append(&mut partition.reverse_adjacency);
    }
    image.entity_arena = into_image(entities);
    image.relation_arena = into_image(relations);
    Ok(image)
}

type Gathered<R> = (Vec<R>, BTreeMap<u64, u64>, BTreeMap<u64, u64>);

fn into_image<K: worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::RecordArenaCheckpointKind>(
    (rows, live, reclaimable): Gathered<worth_relational_storage::internal_port::storage::data::region_head_pages::rows::ArenaImageRow<K>>,
) -> worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::RecordArenaCheckpointImage<K>{
    image_of(
        rows,
        sparse_bitset(live.into_iter().collect()),
        sparse_bitset(reclaimable.into_iter().collect()),
    )
}

fn absorb<R>(
    target: &mut (Vec<R>, BTreeMap<u64, u64>, BTreeMap<u64, u64>),
    rows: Vec<R>,
    live: &worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::DurableBitSet,
    reclaimable: &worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::DurableBitSet,
) {
    target.0.extend(rows);
    for (bits, words) in [(live, &mut target.1), (reclaimable, &mut target.2)] {
        for (word, value) in bitset_words(bits) {
            *words.entry(word).or_default() |= value;
        }
    }
}

/// Every loaded page merged at local rows, with the kind facts its pages
/// carry rebuilt exactly as a whole Head readmission rebuilds them.
fn sparse_partition(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    mut summary: RegionHeadImage,
    pages: &Pages,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<PartitionState, Failure> {
    let mut facts = pages
        .values()
        .map(|page| (**page).clone())
        .collect::<Vec<_>>();
    merge_facts(&mut summary, &mut facts).map_err(|cause| unavailable(cold, cause))?;
    let image = merged_rows(cold.partition_id, pages.values().map(|page| &**page))
        .map_err(|cause| unavailable(cold, cause))?;
    let mut partition = decode_image(lane, cold, image, execution)?;
    install_page_kinds(
        lane,
        &mut partition,
        &summary.kind_projection,
        &summary.history_kind_projection,
        execution,
    )?;
    Ok(partition)
}

fn install_page_kinds(
    lane: &ReconstructionLane<'_>,
    partition: &mut PartitionState,
    current: &[worth_relational_storage::internal_port::storage::partition::RegionRelationProjection],
    history: &[worth_relational_storage::internal_port::storage::partition::RegionRelationProjection],
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Failure> {
    use worth_relational_storage::internal_port::storage::residency::kind_projection::reconstruction::request;
    request::install_sparse_current_for_request(lane, partition, current, execution)?;
    request::rebuild_head_history_for_request(lane, partition, history, execution)
}
