//! Page shares of the current and historical kind commitments, each with
//! outgoing and incoming endpoint-slot subtrees.
use super::RelationalRegionKindCommitment;
use crate::storage::data::region_head_pages::{
    RegionHeadPage, RegionHeadPageRoster, HEAD_PAGE_SPAN_BITS,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::residency::kind_index::{self, KindIndex};
use crate::storage::residency::kind_projection::ProjectionCheckpoint;
use crate::storage::substrate::digest_index::aligned::AlignedSubtree;
use crate::storage::substrate::maintenance::ReconstructionLane;
use crate::storage::substrate::DigestIndex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KindPageCommitment([[Option<AlignedSubtree>; 2]; 2]);

impl KindPageCommitment {
    pub fn capture(
        lane: &ReconstructionLane<'_>,
        page: &RegionHeadPage,
        checkpoint: &mut ProjectionCheckpoint<'_>,
    ) -> Result<Self, Cause> {
        let roots = |projection: &[crate::storage::partition::RegionRelationProjection],
                     checkpoint: &mut ProjectionCheckpoint<'_>| {
            KindIndex::rebuild(lane, projection, checkpoint)?
                .page(page.first_slot, HEAD_PAGE_SPAN_BITS)
        };
        Ok(Self([
            roots(&page.facts.kind_projection, checkpoint)?,
            roots(&page.facts.history_kind_projection, checkpoint)?,
        ]))
    }

    pub fn capture_for_request(
        lane: &ReconstructionLane<'_>,
        page: &RegionHeadPage,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, crate::storage::residency::RelationalResidencyDemandFailure> {
        crate::storage::residency::kind_admission::recover(
            lane,
            request,
            page.partition.partition_id,
            |checkpoint, _| Self::capture(lane, page, checkpoint),
        )
    }

    pub(crate) fn fits(&self, domain: SlotDomain, first: u64) -> bool {
        self.0
            .iter()
            .flatten()
            .flatten()
            .all(|root| domain == SlotDomain::Entity && root.fits(first, HEAD_PAGE_SPAN_BITS))
    }
}

/// Compose current and historical roots from an admitted roster without
/// opening any untouched pages.
pub fn roster_kind_commitment(roster: &RegionHeadPageRoster) -> RelationalRegionKindCommitment {
    let basis = |basis: usize| {
        worth_foundational_identities::facade::CanonicalDigestId::new(kind_index::commitment(
            [0, 1].map(|direction| {
                let roots = roster
                    .pages
                    .iter()
                    .filter_map(|page| page.kinds.0[basis][direction])
                    .collect::<Vec<_>>();
                DigestIndex::compose_aligned(&roots)
            }),
        ))
    };
    RelationalRegionKindCommitment {
        head: basis(0),
        history: basis(1),
    }
}
