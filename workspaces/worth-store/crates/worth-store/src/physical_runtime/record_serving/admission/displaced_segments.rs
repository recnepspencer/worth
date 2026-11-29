use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalSegmentId};

use super::super::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};
use super::super::access::segment_membership::SegmentMembershipReader;
use super::super::residency::serving_artifacts::ServingRecordArtifacts;
use super::bootstrap::{BootstrapTransitionFailure, RecordBootstrapDenial, backend_before_effect};
use crate::physical_runtime::durability::{DisplacedArtifact, RetiredArtifact};

/// A root step that advanced the tail segment to its next generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::record_serving) struct SegmentDisplacement {
    pub(in crate::physical_runtime::record_serving) source_root: u64,
    pub(in crate::physical_runtime::record_serving) segment_id: u64,
    pub(in crate::physical_runtime::record_serving) generation: u64,
}

/// Steps in the publication chain whose superseded tail segment generation
/// remains on disk although the current root reads no frame from it.
///
/// Both an append to the tail page and a rewrite copy the tail page into the
/// segment's next generation. The predecessor generation is garbage exactly
/// when no membership entry of the current root names it: a sealed page or a
/// span rewrite's untouched prefix keeps it, so only the current membership
/// decides. Retirement removes the file; the charge ends with the file.
pub(super) fn retained_displaced_segments(
    prior: &[DurablePhysicalRootManifest],
    current: &DurablePhysicalRootManifest,
    artifacts: &ServingRecordArtifacts,
    membership: &SegmentMembershipReader<'_>,
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
) -> Result<Vec<DisplacedArtifact>, BootstrapTransitionFailure> {
    let mut displaced = Vec::new();
    let mut before = prior.first();
    for root in prior.iter().skip(1).chain(std::iter::once(current)) {
        if let Some(older) = before
            && let Some(charge) = tail_generation_supersession(older, root)
        {
            let artifact = RetiredArtifact::Segment {
                segment: charge.segment_id,
                generation: charge.generation,
            };
            let retained = artifacts
                .retained_bytes(artifact)
                .map_err(backend_before_effect)?;
            if let Some(bytes) = retained
                && unread_by_current_root(membership, allocation, &charge)?
            {
                displaced.push(DisplacedArtifact {
                    source_root: charge.source_root,
                    artifact,
                    bytes,
                });
            }
        }
        before = Some(root);
    }
    Ok(displaced)
}

/// The tail generation `before` read and `after` superseded, if any. A step
/// that opens a new segment supersedes nothing: the old segment's last
/// generation still holds its sealed pages.
pub(in crate::physical_runtime::record_serving) fn tail_generation_supersession(
    before: &DurablePhysicalRootManifest,
    after: &DurablePhysicalRootManifest,
) -> Option<SegmentDisplacement> {
    let before_segment = before.last_inline_segment()?;
    let after_segment = after.last_inline_segment()?;
    if before_segment.segment_id() != after_segment.segment_id()
        || before_segment.generation() == after_segment.generation()
    {
        return None;
    }
    Some(SegmentDisplacement {
        source_root: before.generation(),
        segment_id: before_segment.segment_id().get(),
        generation: before_segment.generation().get(),
    })
}

/// Reads only the membership blocks holding the charged segment.
pub(in crate::physical_runtime::record_serving) fn unread_by_current_root(
    membership: &SegmentMembershipReader<'_>,
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    charge: &SegmentDisplacement,
) -> Result<bool, BootstrapTransitionFailure> {
    let segment =
        PhysicalSegmentId::from_raw(charge.segment_id).map_err(|_| current_root_damaged())?;
    let mut discovery = ManifestDiscoveryCounterSnapshot::default();
    let entries = membership
        .segment_entries(allocation, segment, &mut discovery)
        .map_err(membership_failure)?;
    Ok(entries
        .iter()
        .all(|entry| entry.data_generation() != charge.generation))
}

pub(super) fn membership_failure(failure: ManifestLookupFailure) -> BootstrapTransitionFailure {
    match failure {
        ManifestLookupFailure::Backend(failure) => backend_before_effect(failure),
        ManifestLookupFailure::Residency(denial) => {
            BootstrapTransitionFailure::Denied(RecordBootstrapDenial::from_residency(denial))
        }
        ManifestLookupFailure::Frame(_)
        | ManifestLookupFailure::ResidentAdmission(_)
        | ManifestLookupFailure::Damaged => current_root_damaged(),
    }
}

fn current_root_damaged() -> BootstrapTransitionFailure {
    BootstrapTransitionFailure::Denied(RecordBootstrapDenial::CurrentRootDamaged)
}
