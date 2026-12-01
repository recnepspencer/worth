//! Slot-scoped Head readmission: one head page read under the member limit,
//! preflighted before Serde allocates, admitted only when its rows recompute
//! the roster's content summary, and only the demanded row kept.
use super::*;
use worth_relational_storage::internal_port::storage::data::region_head_pages::split::slot_image;
use worth_relational_storage::internal_port::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRef,
};
use worth_relational_storage::internal_port::storage::residency::slot_lease::ResidentRegionSlot;

pub(super) fn load_slot(
    cold: &RelationalColdRegion,
    source: &Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>,
    reference: &RegionHeadPageRef,
    slot: u64,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<Option<ResidentRegionSlot>, Failure> {
    ReconstructionLane::enter_reconstruction(|lane| {
        let (_contract_memory, contract_bound) =
            funding::contracts(cold.schema.as_ref(), execution)?;
        let length = reference.locator.length;
        check_member_limit(length, limit).map_err(|cause| unavailable(cold, cause))?;
        let _read = funding::Funding::reserve(
            funding::vector::<u8>(usize::try_from(length).map_err(|_| funding::overflow())?)?,
            execution,
        )?;
        funding::work(execution, length)?;
        let bytes = source
            .read_member(reference.locator, limit)
            .map_err(|cause| unavailable(cold, cause))?;
        let payload = paged_head::frame(
            lane,
            cold,
            &bytes,
            reference.locator,
            RelationalRegionImageKind::HeadPage,
        )?;
        let quote =
            funding::region_image::head_page(funding::Raw(payload), contract_bound, execution)
                .map_err(|cause| funding::at_region(cause, cold.partition_id))?;
        funding::work(execution, payload.len() as u64)?;
        let memory = funding::MaterializationFunding::admit(quote, execution)?;
        let page: RegionHeadPage =
            rmp_serde::from_slice(payload).map_err(|_| unavailable(cold, Cause::Damaged))?;
        if page.partition.partition_id != cold.partition_id {
            return Err(unavailable(cold, Cause::Damaged).into());
        }
        page.admit_for(reference)
            .map_err(|cause| unavailable(cold, cause))?;
        layered::admit_page_content(lane, cold, &page, reference, execution)?;
        let Some(image) = slot_image(page, slot).map_err(|cause| unavailable(cold, cause))? else {
            return Ok(None);
        };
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
        Ok(Some(ResidentRegionSlot {
            partition,
            required_symbols,
            _memory: memory.retained.into_memory(),
        }))
    })
}
