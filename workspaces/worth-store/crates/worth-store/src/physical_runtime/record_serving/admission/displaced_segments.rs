use worth_store_physical_format::{DurablePhysicalRootManifest, PhysicalSegmentId};

use super::super::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};
use super::super::access::segment_membership::SegmentMembershipReader;
use super::super::residency::serving_artifacts::ServingRecordArtifacts;
use super::bootstrap::{backend_before_effect, BootstrapTransitionFailure, RecordBootstrapDenial};
use crate::physical_runtime::durability::{DisplacedArtifact, RetiredArtifact};

/// A root step that advanced the tail segment to its next generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::record_serving) struct SegmentDisplacement {
    pub(in crate::physical_runtime::record_serving) source_root: u64,
    pub(in crate::physical_runtime::record_serving) segment_id: u64,
    pub(in crate::physical_runtime::record_serving) generation: u64,
}

/// Segment generation files still on disk that the current root no longer
/// names, each charged with its exact reach window.
///
/// Every generation file is created as its segment's inline tail, and a root
/// names it (as tail or through a membership entry) from that root until the
/// root step that drops its last reference: a tail copy of a one-page file, a
/// rewrite that displaces it, or a sealed-page repack that removes its pages.
/// That naming run is contiguous, so its last root is found by bisecting the
/// retained roots, and the charge's source root is that last root: exactly the
/// charge the step itself made in memory, so a retirement intent recorded
/// before a crash matches the rediscovered charge.
///
/// A generation that was the tail only in roots a checkpoint collapse never
/// wrote, and was sealed when a later commit of that chain opened the next
/// segment, is named on media only through membership: by the first retained
/// root above the chain. Segment ids are allocated in order, so its segment
/// lies from the highest tail segment seen in earlier retained roots through
/// the highest segment named by that root's membership tree.
pub(super) fn retained_displaced_segments<'reader>(
    prior: &'reader [DurablePhysicalRootManifest],
    current: &'reader DurablePhysicalRootManifest,
    artifacts: &ServingRecordArtifacts,
    membership: impl Fn(&'reader DurablePhysicalRootManifest) -> SegmentMembershipReader<'reader>,
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
) -> Result<Vec<DisplacedArtifact>, BootstrapTransitionFailure> {
    let roots = prior
        .iter()
        .chain(std::iter::once(current))
        .collect::<Vec<_>>();
    let candidates = collect_segment_candidates(&roots, |next, segment| {
        let reader = membership(next);
        sealed_generations(&reader, allocation, segment)
    })?;
    let mut displaced = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let current_tail = current
        .last_inline_segment()
        .map(|tail| (tail.segment_id().get(), tail.generation().get()));
    for (born, key) in candidates {
        if Some(key) == current_tail || !seen.insert(key) {
            continue;
        }
        let artifact = RetiredArtifact::Segment {
            segment: key.0,
            generation: key.1,
        };
        let Some(bytes) = artifacts
            .retained_bytes(artifact)
            .map_err(backend_before_effect)?
        else {
            continue;
        };
        let names = |root: &'reader DurablePhysicalRootManifest| {
            names_generation(&membership(root), allocation, root, key)
        };
        if names(current)? {
            continue;
        }
        // `roots[born]` names it and the current root does not: bisect the
        // last root of the contiguous naming run.
        let (mut named, mut unnamed) = (born, roots.len() - 1);
        while unnamed - named > 1 {
            let middle = named + (unnamed - named) / 2;
            if names(roots[middle])? {
                named = middle;
            } else {
                unnamed = middle;
            }
        }
        displaced.push(DisplacedArtifact {
            source_root: roots[named].generation(),
            artifact,
            bytes,
        });
    }
    Ok(displaced)
}

/// Collects candidate `(born_root_index, (segment_id, generation))` pairs from
/// retained roots, scanning sealed segments introduced by collapsed chains
/// even when either boundary root has `last_inline_segment() == None`.
fn collect_segment_candidates<'reader, E>(
    roots: &[&'reader DurablePhysicalRootManifest],
    mut sealed_for_segment: impl FnMut(
        &'reader DurablePhysicalRootManifest,
        u64,
    ) -> Result<std::collections::BTreeSet<u64>, E>,
) -> Result<Vec<(usize, (u64, u64))>, E> {
    let mut candidates = Vec::new();
    let mut lower_segment = 1_u64;
    for (born, root) in roots.iter().enumerate() {
        if let Some(tail) = root.last_inline_segment() {
            let segment = tail.segment_id().get();
            candidates.push((born, (segment, tail.generation().get())));
            lower_segment = lower_segment.max(segment);
        }
        let Some(next) = roots.get(born + 1) else {
            continue;
        };
        let Some(membership_max) = next.segment_root().map(|root| root.last().segment().get())
        else {
            continue;
        };
        let upper_segment = match next.last_inline_segment() {
            Some(next_tail) => {
                let tail_segment = next_tail.segment_id().get();
                if next.generation() > root.generation().saturating_add(1) {
                    membership_max.min(tail_segment)
                } else {
                    membership_max.min(tail_segment.saturating_sub(1))
                }
            }
            None => membership_max,
        };
        if lower_segment > upper_segment {
            continue;
        }
        for segment in lower_segment..=upper_segment {
            for generation in sealed_for_segment(next, segment)? {
                candidates.push((born + 1, (segment, generation)));
            }
        }
    }
    Ok(candidates)
}

/// The data generations `membership` names for `segment`, each once.
fn sealed_generations(
    membership: &SegmentMembershipReader<'_>,
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    segment: u64,
) -> Result<std::collections::BTreeSet<u64>, BootstrapTransitionFailure> {
    let segment = PhysicalSegmentId::from_raw(segment).map_err(|_| current_root_damaged())?;
    let mut discovery = ManifestDiscoveryCounterSnapshot::default();
    Ok(membership
        .segment_entries(allocation, segment, &mut discovery)
        .map_err(membership_failure)?
        .iter()
        .map(|entry| entry.data_generation())
        .collect())
}

/// Whether `root` reads generation `key` of its segment: as its inline tail
/// or through any membership entry.
fn names_generation(
    membership: &SegmentMembershipReader<'_>,
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    root: &DurablePhysicalRootManifest,
    (segment, generation): (u64, u64),
) -> Result<bool, BootstrapTransitionFailure> {
    if root.last_inline_segment().is_some_and(|tail| {
        tail.segment_id().get() == segment && tail.generation().get() == generation
    }) {
        return Ok(true);
    }
    let charge = SegmentDisplacement {
        source_root: root.generation(),
        segment_id: segment,
        generation,
    };
    Ok(!unread_by_current_root(membership, allocation, &charge)?)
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

#[cfg(test)]
#[path = "displaced_segments_tests.rs"]
mod tests;
