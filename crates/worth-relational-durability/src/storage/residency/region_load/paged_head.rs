//! Whole Head readmission of a `REG11` head: the summary member and every
//! page the leaf roster names, each read under the member limit, preflighted
//! before Serde allocates, then merged into the producer's head image.
use super::*;
use worth_relational_storage::internal_port::storage::data::region_head_pages::slot_facts::merge_facts;
use worth_relational_storage::internal_port::storage::data::region_head_pages::split::merge_head_pages;
use worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPage;

/// The merged logical head and the funding its decoded image holds.
pub(super) struct ReadPagedHead {
    pub(super) head: RegionHeadImage,
    pub(super) memory: funding::MaterializationFunding,
}

pub(super) fn read(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    source: &Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
    contract_bound: u64,
) -> Result<ReadPagedHead, Failure> {
    let members = std::iter::once(cold.head)
        .chain(cold.head_pages.members())
        .collect::<Vec<_>>();
    let mut reads = Vec::with_capacity(members.len());
    let mut bytes = Vec::with_capacity(members.len());
    for locator in &members {
        check_member_limit(locator.length, limit).map_err(|cause| unavailable(cold, cause))?;
        reads.push(funding::Funding::reserve(
            funding::vector::<u8>(
                usize::try_from(locator.length).map_err(|_| funding::overflow())?,
            )?,
            execution,
        )?);
        funding::work(execution, locator.length)?;
        source.observe_region_member_read(*locator);
        bytes.push(
            source
                .read_member(*locator, limit)
                .map_err(|cause| unavailable(cold, cause))?,
        );
    }
    let (summary_bytes, page_bytes) = bytes.split_first().ok_or_else(funding::damaged)?;
    let summary = frame(
        lane,
        cold,
        summary_bytes,
        cold.head,
        RelationalRegionImageKind::Head,
    )?;
    let mut pages = Vec::with_capacity(page_bytes.len());
    for (bytes, reference) in page_bytes.iter().zip(&cold.head_pages.pages) {
        let payload = frame(
            lane,
            cold,
            bytes,
            reference.locator,
            RelationalRegionImageKind::HeadPage,
        )?;
        pages.push((payload, reference));
    }
    let quote = funding::region_image::paged_head(
        funding::Raw(summary),
        pages.iter().map(|(payload, _)| funding::Raw(payload)),
        contract_bound,
        execution,
    )
    .map_err(|cause| funding::at_region(cause, cold.partition_id))?;
    // Capacity quotes reserve backing; decoding pays for the bytes it visits.
    funding::work(
        execution,
        bytes.iter().map(|member| member.len() as u64).sum(),
    )?;
    let memory = funding::MaterializationFunding::admit(quote, execution)?;
    let mut head: RegionHeadImage =
        rmp_serde::from_slice(summary).map_err(|_| unavailable(cold, Cause::Damaged))?;
    if head.head_pages != *cold.head_pages {
        return Err(unavailable(cold, Cause::IntegrityMismatch).into());
    }
    let mut decoded = Vec::with_capacity(pages.len());
    for (payload, reference) in pages {
        let page: RegionHeadPage =
            rmp_serde::from_slice(payload).map_err(|_| unavailable(cold, Cause::Damaged))?;
        page.admit_for(reference)
            .map_err(|cause| unavailable(cold, cause))?;
        decoded.push(page);
    }
    merge_facts(&mut head, &mut decoded).map_err(|cause| unavailable(cold, cause))?;
    merge_head_pages(&mut head.partition, decoded).map_err(|cause| unavailable(cold, cause))?;
    drop(reads);
    Ok(ReadPagedHead { head, memory })
}

pub(super) fn frame<'b>(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    bytes: &'b [u8],
    locator: worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
    kind: RelationalRegionImageKind,
) -> Result<&'b [u8], Failure> {
    RelationalRegionImage::decode(
        lane,
        &mut |_, _| Ok(()),
        bytes,
        locator,
        cold.partition_id,
        cold.schema_carrier_digest,
        kind,
    )
    .map(|frame| frame.payload)
    .map_err(|cause| unavailable(cold, cause).into())
}
