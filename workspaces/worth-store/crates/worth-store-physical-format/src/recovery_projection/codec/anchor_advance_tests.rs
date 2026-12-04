//! One recovery projection carries every anchor advance of its root step:
//! the advances round-trip in canonical name order with their generation
//! spans, the retired single-advance tag is refused, and the constructor
//! refuses repeated names or records and released advanced records.
use super::*;
use crate::{
    ExtentArenaId, ExtentArenaRange, ExtentChunkCoordinate, PhysicalGenerationAuthority,
    PhysicalRecordFormatDeclaration, RecordAnchorAdvance, RecordAnchorName,
};

fn record(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

fn advance(name: &str, expected: u64, next: u64, ordinal: u64) -> RecordAnchorAdvance {
    RecordAnchorAdvance::spanning(
        RecordAnchorName::new(name).unwrap(),
        expected,
        next,
        record(ordinal),
        [ordinal as u8; 32],
    )
    .unwrap()
}

/// A projection of `count` extent records whose operation is `operation`.
fn projection(
    count: u64,
    operation: PersistedPhysicalRecoveryOperation,
) -> Option<PersistedPhysicalRecoveryProjection> {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let mut records = Vec::new();
    let mut frames = Vec::new();
    let mut placements = Vec::new();
    for ordinal in 1..=count {
        let identity = record(ordinal);
        let extent = authority
            .record_extent_cell(PhysicalExtentId::from_raw(ordinal + 2).unwrap())
            .with_extent_generation(PhysicalGeneration::from_raw(4).unwrap());
        let range = ExtentArenaRange::new(ExtentArenaId::new(2).unwrap(), 0, 53_248).unwrap();
        let placement =
            DurableExtentRecordPlacement::legacy_unknown(identity, extent, 1, range).unwrap();
        let coordinate =
            RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 2 }, 0, 1).unwrap();
        let subject = PersistedPhysicalDataFrameSubject::ExtentChunk(
            ExtentChunkCoordinate::new(identity, extent, 1, 0, 1).unwrap(),
        );
        records.push(identity);
        frames.push(PersistedPhysicalRecoveryFrame::new(subject, coordinate, &[3]).unwrap());
        placements.push(CurrentPhysicalRecordPlacement::Extent(placement));
    }
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    PersistedPhysicalRecoveryProjection::new_with_operation(
        11,
        root,
        records,
        frames,
        placements,
        vec![],
        vec![],
        operation,
    )
}

fn limits(count: u64) -> PhysicalRecoveryProjectionDecodeLimits {
    PhysicalRecoveryProjectionDecodeLimits {
        frames: count,
        record_identities: count,
        placements: count,
        segment_updates: 0,
        manifests: 0,
        total_entries: 2 * count + 4,
        inline_allocations: 0,
    }
}

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

#[test]
fn every_anchor_advance_of_one_root_step_round_trips_with_its_generation_span() {
    let anchored = PersistedRecordAnchorAdvances::new(
        vec![
            advance("world.occurrences", 4, 5, 3),
            advance("query.obligations", 7, 10, 1),
            advance("relational.canonical-commits", 0, 1, 2),
        ],
        12,
        vec![],
    )
    .unwrap();
    let names: Vec<_> = anchored
        .advances()
        .iter()
        .map(|advance| advance.name().as_str().to_owned())
        .collect();
    assert_eq!(
        names,
        [
            "query.obligations",
            "relational.canonical-commits",
            "world.occurrences"
        ]
    );
    let projection = projection(
        3,
        PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(anchored),
    )
    .expect("every advanced record is a record of the step");
    let bytes = projection.encode();
    let decoded = PersistedPhysicalRecoveryProjection::decode(&bytes, limits(3), format());
    assert_eq!(decoded, Ok(projection.clone()));
    let PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(decoded) =
        decoded.unwrap().operation().clone()
    else {
        panic!("the operation is an anchor advance")
    };
    assert_eq!(decoded.advances()[0].next_generation(), 10);

    // The retired single-advance tag is refused, never reinterpreted.
    let binding_prefix = [11, 12, 0, 0, 0, 0, 0, 0, 0, 3];
    let tag = bytes
        .windows(binding_prefix.len())
        .position(|window| window == binding_prefix)
        .expect("tag 11, the candidate generation and the advance count lead the binding");
    let mut retired = bytes.clone();
    retired[tag] = 10;
    assert!(PersistedPhysicalRecoveryProjection::decode(&retired, limits(3), format()).is_err());
}

#[test]
fn a_step_whose_advanced_record_is_not_its_own_is_not_a_projection() {
    let anchored =
        PersistedRecordAnchorAdvances::new(vec![advance("court.ledger", 0, 1, 9)], 12, vec![])
            .unwrap();
    assert!(projection(
        2,
        PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(anchored)
    )
    .is_none());
}

#[test]
fn advances_refuse_repeated_names_repeated_records_and_released_advanced_records() {
    let make = |advances, released| PersistedRecordAnchorAdvances::new(advances, 12, released);
    assert!(
        make(vec![], vec![]).is_none(),
        "an empty step advances nothing"
    );
    assert!(make(
        vec![
            advance("court.ledger", 0, 1, 1),
            advance("court.ledger", 1, 2, 2)
        ],
        vec![]
    )
    .is_none());
    assert!(make(
        vec![advance("court.a", 0, 1, 1), advance("court.b", 0, 1, 1)],
        vec![]
    )
    .is_none());
    assert!(make(vec![advance("court.a", 0, 1, 1)], vec![record(1)]).is_none());
    let bound = crate::MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES as u64;
    let many = |count: u64| {
        (1..=count)
            .map(|ordinal| advance(&format!("court.n{ordinal}"), 0, 1, ordinal))
            .collect::<Vec<_>>()
    };
    assert!(make(many(bound), vec![]).is_some());
    assert!(make(many(bound + 1), vec![]).is_none());
    assert!(RecordAnchorAdvance::spanning(
        RecordAnchorName::new("court.a").unwrap(),
        3,
        3,
        record(1),
        [1; 32]
    )
    .is_none());
    assert!(
        crate::RecordAnchorTable::EMPTY
            .advanced_all(&[advance("court.a", 0, 1, 1), advance("court.a", 1, 2, 2)])
            .is_err(),
        "advanced_all rejects duplicate anchor names"
    );
}

#[test]
fn decode_anchor_advances_charges_entry_budget() {
    let anchored = PersistedRecordAnchorAdvances::new(
        vec![advance("court.a", 0, 1, 1), advance("court.b", 0, 1, 2)],
        12,
        vec![],
    )
    .unwrap();
    let encoded = projection(
        2,
        PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(anchored),
    )
    .unwrap()
    .encode();
    let tight = PhysicalRecoveryProjectionDecodeLimits {
        total_entries: 3,
        ..limits(2)
    };
    assert_eq!(
        PersistedPhysicalRecoveryProjection::decode(&encoded, tight, format()),
        Err(PhysicalRecoveryProjectionDenial::EntryLimit),
        "anchor advances draw from the shared entry limit"
    );
    let exact = PhysicalRecoveryProjectionDecodeLimits {
        total_entries: 4,
        ..limits(2)
    };
    assert!(PersistedPhysicalRecoveryProjection::decode(&encoded, exact, format()).is_ok());
}

#[test]
fn tag_eleven_keeps_canonical_wire_bytes() {
    // Exact vectors from the previous tag-11 writer, including a full-width
    // name, canonical sorting, generation spans and the release sequence.
    for (count, released, fixture) in [
        (
            1,
            vec![],
            include_bytes!("anchor_advance/tag11-one-advance.bin").as_slice(),
        ),
        (
            crate::MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES as u64,
            vec![record(90), record(91)],
            include_bytes!("anchor_advance/tag11-full-advances-with-releases.bin").as_slice(),
        ),
    ] {
        let advances = (1..=count)
            .rev()
            .map(|i| {
                let name = if i == 1 {
                    "a0123456789012345678901234567890".to_owned()
                } else {
                    format!("court.{i}")
                };
                advance(&name, i - 1, i + 2, i)
            })
            .collect();
        let anchored = PersistedRecordAnchorAdvances::new(advances, 12, released).unwrap();
        let value = projection(
            count,
            PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(anchored),
        )
        .unwrap();
        assert_eq!(value.encode(), fixture);
        let mut member = vec![0xA5; 13];
        value.append_delimited_in_redo_member(&mut member, RedoMemberRecords::new(&|_| None));
        assert_eq!(&member[..13], &[0xA5; 13]);
        assert_eq!(&member[13..21], &(fixture.len() as u64).to_le_bytes());
        assert_eq!(&member[21..], fixture);
    }
}
