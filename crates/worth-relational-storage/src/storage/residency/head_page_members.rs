//! `REG10` head members: one summary member plus one member per head page.
//!
//! Both producers (ordinary checkpoint capture and Complete emission) hand a
//! whole logical [`RegionHeadImage`] and its region commitment here; the rows
//! and every per-slot fact move into aligned pages, each roster entry carries
//! its page's content summary, and the summary keeps only its roster.
//! Readers admit a page only as the page its leaf roster names.
use super::kind_commitment::KindPageCommitment;
use super::region_image::{RegionHeadImage, RelationalRegionImage, RelationalRegionImageKind};
use crate::durability::medium::RelationalDurableMemberLocator;
use crate::identity::data::PartitionId;
use crate::storage::data::region_head_pages::rows::bitset_words;
use crate::storage::data::region_head_pages::slot_facts::split_facts;
use crate::storage::data::region_head_pages::split::split_head_image;
use crate::storage::data::region_head_pages::{
    page_half, RegionHeadPage, RegionHeadPageRef, RegionHeadPageRoster, RegionPageContent,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::overlay::PartitionContentCommitment;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::substrate::maintenance::ReconstructionLane;

/// The encoded summary member, the page roster and every page member.
#[derive(Clone)]
pub struct EncodedPagedHead<B> {
    pub summary: (RelationalDurableMemberLocator, B),
    pub roster: RegionHeadPageRoster,
    pub pages: Vec<(RelationalDurableMemberLocator, B)>,
}

/// Ordinary capture: admits every encoded byte through `checkpoint`.
pub fn encode_paged_head(
    lane: &ReconstructionLane<'_>,
    checkpoint: &mut dyn FnMut(u64, u64) -> Result<(), Cause>,
    partition_id: PartitionId,
    schema_carrier_digest: [u8; 32],
    mut head: RegionHeadImage,
    commitment: &PartitionContentCommitment,
) -> Result<EncodedPagedHead<Vec<u8>>, Cause> {
    let split = split_pages(&mut head, commitment)?;
    let mut roster = RegionHeadPageRoster::default();
    let mut pages = Vec::new();
    for (page, content) in split {
        let encoded = RelationalRegionImage::encode(
            lane,
            checkpoint,
            partition_id,
            schema_carrier_digest,
            RelationalRegionImageKind::HeadPage,
            &page,
        )?;
        let kinds = KindPageCommitment::capture(lane, &page, checkpoint)?;
        roster
            .pages
            .push(reference(&page, encoded.0, content, kinds));
        pages.push(encoded);
    }
    head.head_pages = roster.clone();
    let summary = RelationalRegionImage::encode(
        lane,
        checkpoint,
        partition_id,
        schema_carrier_digest,
        RelationalRegionImageKind::Head,
        &head,
    )?;
    Ok(EncodedPagedHead {
        summary,
        roster,
        pages,
    })
}

/// Complete emission: each member is encoded under the original request.
pub(in crate::internal_port::storage::residency) fn emit_paged_head_for_request(
    lane: &ReconstructionLane<'_>,
    partition_id: PartitionId,
    schema_carrier_digest: [u8; 32],
    mut head: RegionHeadImage,
    commitment: &PartitionContentCommitment,
    request: &worth_execution::ExecutionRequest<'_, '_>,
    sink: &mut dyn super::checkpoint_capture::complete::CompleteRegionMemberSink,
) -> Result<
    (RelationalDurableMemberLocator, RegionHeadPageRoster),
    crate::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial,
>{
    let split = split_pages(&mut head, commitment).map_err(|cause| {
        crate::storage::data::RelationalStorageUnavailable {
            subject: crate::storage::data::RelationalStorageSubject::Region(partition_id),
            cause,
        }
    })?;
    let mut roster = RegionHeadPageRoster::default();
    for (page, content) in split {
        let encoded = RelationalRegionImage::encode_for_request(
            partition_id,
            schema_carrier_digest,
            RelationalRegionImageKind::HeadPage,
            &page,
            request,
        )?;
        let kinds = KindPageCommitment::capture_for_request(lane, &page, request)
            .map_err(crate::durability::data::recovery_stop::RelationalRecoveryStop::from)?;
        roster
            .pages
            .push(reference(&page, encoded.0, content, kinds));
        sink.emit(encoded.0, encoded.1)?;
    }
    head.head_pages = roster.clone();
    let summary = RelationalRegionImage::encode_for_request(
        partition_id,
        schema_carrier_digest,
        RelationalRegionImageKind::Head,
        &head,
        request,
    )?;
    sink.emit(summary.0, summary.1)?;
    Ok((summary.0, roster))
}

/// Decodes `bytes` as exactly the page `reference` names in this region.
pub fn decode_head_page(
    lane: &ReconstructionLane<'_>,
    checkpoint: &mut dyn FnMut(u64, u64) -> Result<(), Cause>,
    bytes: &[u8],
    reference: &RegionHeadPageRef,
    partition_id: PartitionId,
    schema_carrier_digest: [u8; 32],
) -> Result<RegionHeadPage, Cause> {
    let frame = RelationalRegionImage::decode(
        lane,
        checkpoint,
        bytes,
        reference.locator,
        partition_id,
        schema_carrier_digest,
        RelationalRegionImageKind::HeadPage,
    )?;
    let page: RegionHeadPage = rmp_serde::from_slice(frame.payload).map_err(|_| Cause::Damaged)?;
    if page.partition.partition_id != partition_id {
        return Err(Cause::Damaged);
    }
    page.admit_for(reference)?;
    Ok(page)
}

/// Moves `head`'s rows and per-slot facts into pages, each with its content
/// summary read off `commitment`.
fn split_pages(
    head: &mut RegionHeadImage,
    commitment: &PartitionContentCommitment,
) -> Result<Vec<(RegionHeadPage, RegionPageContent)>, Cause> {
    let mut pages = split_head_image(&mut head.partition)?;
    split_facts(head, &mut pages)?;
    pages
        .into_iter()
        .map(|page| {
            let (live, reclaimable) = match page.domain {
                SlotDomain::Entity => (
                    &page.partition.entity_arena.live_bitset,
                    &page.partition.entity_arena.reclaimable_bitset,
                ),
                SlotDomain::Relation => (
                    &page.partition.relation_arena.live_bitset,
                    &page.partition.relation_arena.reclaimable_bitset,
                ),
            };
            let half = |bits| {
                bitset_words(bits)
                    .into_iter()
                    .find(|(word, _)| *word == page.first_slot / 64)
                    .map_or(0, |(_, value)| page_half(value, page.first_slot))
            };
            let content = commitment
                .page_content(page.domain, page.first_slot, half(live), half(reclaimable))
                .map_err(|_| Cause::IntegrityMismatch)?;
            Ok((page, content))
        })
        .collect()
}

fn reference(
    page: &RegionHeadPage,
    locator: RelationalDurableMemberLocator,
    content: RegionPageContent,
    kinds: KindPageCommitment,
) -> RegionHeadPageRef {
    RegionHeadPageRef {
        domain: page.domain,
        first_slot: page.first_slot,
        locator,
        content,
        kinds,
    }
}
