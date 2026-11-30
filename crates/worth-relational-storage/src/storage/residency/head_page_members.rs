//! `REG9` head members: one summary member plus one member per head page.
//!
//! Both producers (ordinary checkpoint capture and Complete emission) hand a
//! whole logical [`RegionHeadImage`] here; the rows move into aligned pages
//! and the summary keeps projections, frontiers and the bare partition shape.
//! Readers admit a page only as the page its leaf roster names.
use super::region_image::{RegionHeadImage, RelationalRegionImage, RelationalRegionImageKind};
use crate::durability::medium::RelationalDurableMemberLocator;
use crate::identity::data::PartitionId;
use crate::storage::data::region_head_pages::split::split_head_image;
use crate::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRef, RegionHeadPageRoster,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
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
) -> Result<EncodedPagedHead<Vec<u8>>, Cause> {
    let split = split_head_image(&mut head.partition)?;
    let mut roster = RegionHeadPageRoster::default();
    let mut pages = Vec::new();
    for page in split {
        let encoded = RelationalRegionImage::encode(
            lane,
            checkpoint,
            partition_id,
            schema_carrier_digest,
            RelationalRegionImageKind::HeadPage,
            &page,
        )?;
        roster.pages.push(reference(&page, encoded.0));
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
pub fn encode_paged_head_for_request(
    partition_id: PartitionId,
    schema_carrier_digest: [u8; 32],
    mut head: RegionHeadImage,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<
    EncodedPagedHead<worth_execution::ExecutionImmutableBytes>,
    crate::durability::data::recovery_stop::RelationalRecoveryStop,
> {
    let split = split_head_image(&mut head.partition).map_err(|cause| {
        crate::storage::data::RelationalStorageUnavailable {
            subject: crate::storage::data::RelationalStorageSubject::Region(partition_id),
            cause,
        }
    })?;
    let mut roster = RegionHeadPageRoster::default();
    let mut pages = Vec::new();
    for page in split {
        let encoded = RelationalRegionImage::encode_for_request(
            partition_id,
            schema_carrier_digest,
            RelationalRegionImageKind::HeadPage,
            &page,
            request,
        )?;
        roster.pages.push(reference(&page, encoded.0));
        pages.push(encoded);
    }
    head.head_pages = roster.clone();
    let summary = RelationalRegionImage::encode_for_request(
        partition_id,
        schema_carrier_digest,
        RelationalRegionImageKind::Head,
        &head,
        request,
    )?;
    Ok(EncodedPagedHead {
        summary,
        roster,
        pages,
    })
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

fn reference(page: &RegionHeadPage, locator: RelationalDurableMemberLocator) -> RegionHeadPageRef {
    RegionHeadPageRef {
        domain: page.domain,
        first_slot: page.first_slot,
        locator,
    }
}
