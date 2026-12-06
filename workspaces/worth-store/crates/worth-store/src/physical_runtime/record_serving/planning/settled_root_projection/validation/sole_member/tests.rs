//! The sole member's admission against the group admission of a group of
//! that one member, on every small world of records, placements, drops,
//! segment updates and removals. Mirrors
//! `specs/lean/sole_member_projection/SoleMemberProjection.lean`.
use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, DurablePhysicalRootManifest,
    ExtentArenaId, ExtentArenaRange, PhysicalExtentId, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalPageId, PhysicalRecordFormatDeclaration,
    PhysicalSegmentId, RecordArtifactFile, RecordFrameCoordinate, RecordSegmentPageManifestEntry,
    SegmentPageKey,
};

use super::super::validate_members;
use super::*;
use crate::physical_runtime::{
    AdmittedPhysicalRecordFormat, ManifestEntryCapacity, PhysicalRecordPlacementPolicy,
};

fn id(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

fn route(ordinal: u64) -> CurrentPhysicalRecordPlacement {
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(
            id(ordinal),
            extent,
            32,
            ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), (ordinal - 1) * 4096, 4096)
                .unwrap(),
        )
        .unwrap(),
    )
}

fn page(page: u64) -> SegmentPageKey {
    SegmentPageKey::new(
        PhysicalSegmentId::from_raw(1).unwrap(),
        PhysicalPageId::from_raw(page).unwrap(),
    )
}

fn page_entry(page: u64) -> RecordSegmentPageManifestEntry {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).unwrap();
    let page_cell = authority
        .page_cell(segment, PhysicalPageId::from_raw(page).unwrap())
        .with_page_generation(PhysicalGeneration::from_raw(1).unwrap());
    let segment_cell = authority
        .segment_cell(segment)
        .with_segment_generation(PhysicalGeneration::from_raw(1).unwrap());
    RecordSegmentPageManifestEntry::new(page_cell, segment_cell, 8, 0).unwrap()
}

fn member() -> PreparedPhysicalRootProjection {
    let root = DurablePhysicalRootManifest::builder(1, 1, 64, 1)
        .admit()
        .unwrap();
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    PreparedPhysicalRootProjection::record_less(root, placement, NonZeroU64::new(4_096).unwrap())
}

/// The members of `bits` over `universe`, in increasing order.
fn subset(bits: u32, universe: u64) -> impl Iterator<Item = u64> {
    (1..=universe).filter(move |value| bits & (1 << (value - 1)) != 0)
}

/// Every record list of length at most three over two identities, in every
/// order and with every repetition.
fn record_lists() -> Vec<Vec<u64>> {
    let mut lists = vec![Vec::new()];
    let mut frontier = vec![Vec::new()];
    for _ in 0..3 {
        frontier = frontier
            .iter()
            .flat_map(|list: &Vec<u64>| {
                (1..=2).map(move |record| [list.as_slice(), &[record]].concat())
            })
            .collect();
        lists.extend(frontier.iter().cloned());
    }
    lists
}

#[test]
fn the_sole_member_admission_refuses_exactly_as_the_group_admission() {
    let mut denials = BTreeMap::<String, usize>::new();
    for records in record_lists() {
        for (placed, dropped) in (0..8).flat_map(|p| (0..8).map(move |d| (p, d))) {
            for (updated, removed) in (0..4).flat_map(|u| (0..4).map(move |r| (u, r))) {
                let mut member = member();
                member.records = records.iter().copied().map(id).collect();
                member.placements = subset(placed, 3).map(|r| (id(r), route(r))).collect();
                member.drop_records = subset(dropped, 3).map(id).collect();
                member.segment_updates = subset(updated, 2)
                    .map(|p| (page(p), page_entry(p)))
                    .collect();
                member.segment_removals = subset(removed, 2).map(page).collect();
                let sole = validate_sole_member(&member);
                assert_eq!(
                    sole,
                    validate_members(std::slice::from_ref(&member)),
                    "records {records:?} placed {placed:b} dropped {dropped:b} \
                     updated {updated:b} removed {removed:b}"
                );
                *denials.entry(format!("{sole:?}")).or_default() += 1;
            }
        }
    }
    // The world reaches every outcome the sole member can produce.
    for outcome in [
        "Ok(4096)",
        "Err(DuplicateRecord)",
        "Err(DuplicateSegmentUpdate)",
        "Err(DropConflictsWithPlacement)",
    ] {
        assert!(
            denials.get(outcome).is_some_and(|count| *count > 0),
            "{outcome}: {denials:?}"
        );
    }
}

#[test]
fn payload_ranges_refuse_repeats_and_overlaps_as_the_group_admission() {
    let range = |offset, length| {
        let artifact = RecordArtifactFile::ExtentArena { arena: 1 };
        (
            RecordFrameCoordinate::new(artifact, offset, length).unwrap(),
            Vec::new(),
        )
    };
    let cases = [
        (vec![], Ok(NonZeroU64::new(4_096).unwrap())),
        (
            vec![range(4096, 104), range(8192, 104)],
            Ok(NonZeroU64::new(4_096).unwrap()),
        ),
        (
            vec![range(4096, 104), range(4096, 104)],
            Err(SettledRootProjectionMergeDenial::DuplicatePayloadManifest),
        ),
        (
            vec![range(4096, 104), range(4100, 104)],
            Err(SettledRootProjectionMergeDenial::OverlappingPayloadManifest),
        ),
    ];
    for (payloads, expected) in cases {
        let mut member = member();
        member.payload_manifests = payloads;
        // A repeated record is refused before any payload range is read.
        assert_eq!(validate_sole_member(&member), expected);
        assert_eq!(validate_members(std::slice::from_ref(&member)), expected);
        member.records = vec![id(1), id(1)];
        assert_eq!(
            validate_sole_member(&member),
            Err(SettledRootProjectionMergeDenial::DuplicateRecord)
        );
    }
}

#[test]
fn sorted_key_runs_intersect_exactly_when_they_share_a_key() {
    for (left, right) in (0..32).flat_map(|l| (0..32).map(move |r| (l, r))) {
        let left = subset(left, 5).collect::<BTreeSet<_>>();
        let right = subset(right, 5).collect::<BTreeSet<_>>();
        assert_eq!(
            sorted_keys_intersect(left.iter(), right.iter()),
            !left.is_disjoint(&right),
            "{left:?} {right:?}"
        );
    }
}
