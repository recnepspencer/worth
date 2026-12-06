//! Admission of the settled members one root publication merges: they share
//! a source root, placement policy and capacity transition, and no record,
//! payload range, placement, drop or segment page is claimed twice.
use std::{collections::BTreeSet, num::NonZeroU64};

use worth_proof::NonEmpty;
use worth_store_physical_format::{PersistedRecordIdentity, RecordFrameCoordinate};

use super::{PreparedPhysicalRootProjection, SettledRootProjectionMergeDenial};

mod sole_member;

/// The group's admission: one member's own relations, or every member's
/// against the others. Both refuse with the same denial, checked in the same
/// order (`specs/lean/sole_member_projection`).
pub(super) fn validate(
    projections: &NonEmpty<PreparedPhysicalRootProjection>,
) -> Result<NonZeroU64, SettledRootProjectionMergeDenial> {
    match projections.as_slice() {
        [sole] => sole_member::validate_sole_member(sole),
        members => validate_members(members),
    }
}

fn validate_members(
    members: &[PreparedPhysicalRootProjection],
) -> Result<NonZeroU64, SettledRootProjectionMergeDenial> {
    let first = &members[0];
    let mut allocation_bytes = 0_u64;
    let mut records = BTreeSet::<PersistedRecordIdentity>::new();
    let mut payload_artifacts = BTreeSet::<RecordFrameCoordinate>::new();
    let mut placements = BTreeSet::new();
    let mut drops = BTreeSet::new();
    let mut segment_updates = BTreeSet::new();
    let mut saw_directory_update = false;
    let mut saw_blob_publication_update = false;
    let mut saw_blob_quarantine_update = false;
    let mut saw_anchor_advance = false;
    for projection in members {
        if projection.source_root != first.source_root {
            return Err(SettledRootProjectionMergeDenial::SourceRootMismatch);
        }
        if projection.placement != first.placement {
            return Err(SettledRootProjectionMergeDenial::PlacementPolicyMismatch);
        }
        if projection.manifest_capacity_transition != first.manifest_capacity_transition {
            return Err(SettledRootProjectionMergeDenial::ManifestCapacityTransitionMismatch);
        }
        admit_unique_directory_update(
            &mut saw_directory_update,
            projection.derived_updates.directory.is_some(),
        )?;
        admit_unique_blob_publication_update(
            &mut saw_blob_publication_update,
            projection.derived_updates.latest_blob_publication.is_some(),
        )?;
        admit_unique_blob_quarantine_update(
            &mut saw_blob_quarantine_update,
            projection.derived_updates.latest_blob_quarantine.is_some(),
        )?;
        if !projection.derived_updates.record_anchor_advances.is_empty()
            && std::mem::replace(&mut saw_anchor_advance, true)
        {
            return Err(SettledRootProjectionMergeDenial::DuplicateRecordAnchorAdvance);
        }
        allocation_bytes = allocation_bytes
            .checked_add(projection.root_publication_allocation_bytes().get())
            .ok_or(SettledRootProjectionMergeDenial::AllocationBudgetOverflow)?;
        for record in &projection.records {
            if !records.insert(*record) {
                return Err(SettledRootProjectionMergeDenial::DuplicateRecord);
            }
        }
        for (artifact, _) in &projection.payload_manifests {
            insert_payload_range(&mut payload_artifacts, *artifact)?;
        }
        for record in projection.placements.keys() {
            if !placements.insert(*record) {
                return Err(SettledRootProjectionMergeDenial::DuplicatePlacement);
            }
        }
        for record in &projection.drop_records {
            if !drops.insert(*record) {
                return Err(SettledRootProjectionMergeDenial::DuplicateDroppedRecord);
            }
        }
        // A page is updated or removed by at most one member.
        for page in projection
            .segment_updates
            .keys()
            .chain(projection.segment_removals.iter())
        {
            if !segment_updates.insert(*page) {
                return Err(SettledRootProjectionMergeDenial::DuplicateSegmentUpdate);
            }
        }
    }
    if drops.iter().any(|record| placements.contains(record)) {
        return Err(SettledRootProjectionMergeDenial::DropConflictsWithPlacement);
    }
    NonZeroU64::new(allocation_bytes)
        .ok_or(SettledRootProjectionMergeDenial::AllocationBudgetOverflow)
}

fn admit_unique_directory_update(
    saw_directory_update: &mut bool,
    member_updates_directory: bool,
) -> Result<(), SettledRootProjectionMergeDenial> {
    if member_updates_directory && std::mem::replace(saw_directory_update, true) {
        return Err(SettledRootProjectionMergeDenial::DuplicateDerivedDirectoryUpdate);
    }
    Ok(())
}

fn admit_unique_blob_publication_update(
    saw_blob_publication_update: &mut bool,
    member_publishes_blob: bool,
) -> Result<(), SettledRootProjectionMergeDenial> {
    if member_publishes_blob && std::mem::replace(saw_blob_publication_update, true) {
        return Err(SettledRootProjectionMergeDenial::DuplicateBlobPublicationUpdate);
    }
    Ok(())
}

fn admit_unique_blob_quarantine_update(
    saw_blob_quarantine_update: &mut bool,
    member_updates_quarantine: bool,
) -> Result<(), SettledRootProjectionMergeDenial> {
    if member_updates_quarantine && std::mem::replace(saw_blob_quarantine_update, true) {
        return Err(SettledRootProjectionMergeDenial::DuplicateBlobQuarantineUpdate);
    }
    Ok(())
}

pub(super) fn insert_payload_range(
    ranges: &mut BTreeSet<RecordFrameCoordinate>,
    coordinate: RecordFrameCoordinate,
) -> Result<(), SettledRootProjectionMergeDenial> {
    if ranges.contains(&coordinate) {
        return Err(SettledRootProjectionMergeDenial::DuplicatePayloadManifest);
    }
    let overlaps = |other: &RecordFrameCoordinate| {
        other.artifact() == coordinate.artifact()
            && other.offset() < coordinate.offset() + u64::from(coordinate.length())
            && coordinate.offset() < other.offset() + u64::from(other.length())
    };
    if ranges.range(..coordinate).next_back().is_some_and(overlaps)
        || ranges.range(coordinate..).next().is_some_and(overlaps)
    {
        return Err(SettledRootProjectionMergeDenial::OverlappingPayloadManifest);
    }
    ranges.insert(coordinate);
    Ok(())
}

#[cfg(test)]
mod payload_range_tests {
    use super::*;
    use worth_store_physical_format::RecordArtifactFile;

    #[test]
    fn shared_arena_accepts_disjoint_manifests_but_rejects_partial_overlap() {
        let range = |arena, offset, length| {
            RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena }, offset, length)
                .unwrap()
        };
        let mut ranges = BTreeSet::new();
        insert_payload_range(&mut ranges, range(1, 4096, 104)).unwrap();
        insert_payload_range(&mut ranges, range(1, 8192, 104)).unwrap();
        insert_payload_range(&mut ranges, range(2, 4096, 104)).unwrap();
        assert_eq!(
            insert_payload_range(&mut ranges, range(1, 4096, 104)),
            Err(SettledRootProjectionMergeDenial::DuplicatePayloadManifest)
        );
        assert_eq!(
            insert_payload_range(&mut ranges, range(1, 4097, 104)),
            Err(SettledRootProjectionMergeDenial::OverlappingPayloadManifest)
        );
        assert_eq!(
            insert_payload_range(&mut ranges, range(1, 4080, 104)),
            Err(SettledRootProjectionMergeDenial::OverlappingPayloadManifest)
        );
    }
}

#[cfg(test)]
mod directory_group_tests {
    use super::*;

    #[test]
    fn two_classified_directory_members_in_one_group_are_denied() {
        let mut saw_directory_update = false;
        for classified in [false, true, false] {
            admit_unique_directory_update(&mut saw_directory_update, classified).unwrap();
        }
        assert_eq!(
            admit_unique_directory_update(&mut saw_directory_update, true),
            Err(SettledRootProjectionMergeDenial::DuplicateDerivedDirectoryUpdate)
        );
    }

    #[test]
    fn two_blob_publication_members_in_one_group_are_denied_before_last_wins() {
        let mut saw_blob_publication_update = false;
        admit_unique_blob_publication_update(&mut saw_blob_publication_update, true).unwrap();
        assert_eq!(
            admit_unique_blob_publication_update(&mut saw_blob_publication_update, true),
            Err(SettledRootProjectionMergeDenial::DuplicateBlobPublicationUpdate)
        );
    }

    #[test]
    fn two_quarantine_members_in_one_group_are_denied_before_last_wins() {
        let mut saw = false;
        admit_unique_blob_quarantine_update(&mut saw, true).unwrap();
        assert_eq!(
            admit_unique_blob_quarantine_update(&mut saw, true),
            Err(SettledRootProjectionMergeDenial::DuplicateBlobQuarantineUpdate)
        );
    }
}
