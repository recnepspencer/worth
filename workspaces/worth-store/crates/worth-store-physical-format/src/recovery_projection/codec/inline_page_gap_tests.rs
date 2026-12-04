//! An inline page frame is written without its zero gap and restored exactly;
//! a gapped frame that could not have been written is refused before any
//! allocation.
use super::frame_coordinate::FrameBytes;
use super::inline_page_gap::{elide_zero_gap, restored_gap, MAXIMUM_GAPPED_FRAME_BYTES};
use super::*;
use crate::{
    encode_inline_page, inspect_inline_page, InlineRecordAppend, PageGenerationCell,
    PhysicalRecordFormatDeclaration, PhysicalRecordSlot, SlotGenerationCell,
};

fn authority() -> PhysicalGenerationAuthority {
    PhysicalGenerationAuthority::for_canonical_physical_format()
}

fn page_cell() -> PageGenerationCell {
    authority()
        .page_cell(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(2).unwrap(),
        )
        .with_page_generation(PhysicalGeneration::from_raw(3).unwrap())
}

fn slot_cell(slot: u16) -> SlotGenerationCell {
    authority()
        .slot_cell(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(2).unwrap(),
            PhysicalRecordSlot::from_raw(slot).unwrap(),
        )
        .with_slot_generation(PhysicalGeneration::from_raw(3).unwrap())
}

fn coordinate(length: usize) -> RecordFrameCoordinate {
    let artifact = RecordArtifactFile::Segment {
        segment: 1,
        generation: 1,
    };
    RecordFrameCoordinate::new(artifact, 0, length as u32).unwrap()
}

/// A projection carrying `bytes` as its one inline page frame.
fn projection(bytes: &[u8]) -> PersistedPhysicalRecoveryProjection {
    let record = PersistedRecordIdentity::new([7; 16], 9).unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    let subject = PersistedPhysicalDataFrameSubject::InlinePage(page_cell());
    let frame = PersistedPhysicalRecoveryFrame::new(subject, coordinate(bytes.len()), bytes);
    PersistedPhysicalRecoveryProjection::new(
        11,
        root,
        vec![record],
        vec![frame.unwrap()],
        vec![],
        vec![],
        vec![],
    )
    .unwrap()
}

fn limits() -> PhysicalRecoveryProjectionDecodeLimits {
    PhysicalRecoveryProjectionDecodeLimits {
        frames: 1,
        record_identities: 1,
        placements: 0,
        segment_updates: 0,
        manifests: 0,
        total_entries: 1,
        inline_allocations: 0,
    }
}

fn decode(
    bytes: &[u8],
) -> Result<PersistedPhysicalRecoveryProjection, PhysicalRecoveryProjectionDenial> {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    PersistedPhysicalRecoveryProjection::decode(bytes, limits(), format)
}

/// A frame with no zero byte at all.
fn dense(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index % 251) as u8 + 1).collect()
}

/// One frame on the wire, written with the codec's own subject writer.
fn gapped_wire(length: usize, head: &[u8], tail: &[u8]) -> Vec<u8> {
    let subject = PersistedPhysicalDataFrameSubject::InlinePage(page_cell());
    let mut wire = Vec::new();
    write_subject_coordinate(&mut wire, subject, coordinate(length), FrameBytes::ZeroGap);
    field(&mut wire, head);
    field(&mut wire, tail);
    wire
}

fn read(wire: &[u8]) -> Result<PersistedPhysicalRecoveryFrame, PhysicalRecoveryProjectionDenial> {
    let mut remaining_gap = MAXIMUM_GAPPED_FRAME_BYTES;
    read_frame(
        wire,
        &[],
        None,
        &mut 0,
        &mut remaining_gap,
        &mut decode_storage::UnrestrictedDecodeStorage,
    )
    .map_err(decode_storage::projection_denial)
}

#[derive(Default)]
struct CountingStorage {
    requests: usize,
    total_bytes: u64,
}

impl PhysicalRecoveryDecodeStorage for CountingStorage {
    type Denial = ();
    fn admit_allocation(&mut self, bytes: u64) -> Result<(), ()> {
        self.requests += 1;
        self.total_bytes += bytes;
        Ok(())
    }
}

#[test]
fn a_real_inline_page_rides_without_its_free_gap_and_restores_exactly() {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let first = PersistedRecordIdentity::new([1; 16], 1).unwrap();
    let second = PersistedRecordIdentity::new([2; 16], 2).unwrap();
    let records = [
        InlineRecordAppend::new(first, slot_cell(1), &[0xA5; 700]),
        InlineRecordAppend::new(second, slot_cell(2), &[0x5A; 900]),
    ];
    let page = encode_inline_page(format, page_cell(), &records).unwrap();
    let free = inspect_inline_page(format, &page).unwrap().free_bytes() as usize;
    let gapped = projection(&page);
    let wire = gapped.encode();
    let mut literal_page = page.clone();
    // The same page with its gap filled is written literally: the wire differs
    // by at least the free gap less the one extra length prefix.
    literal_page
        .iter_mut()
        .filter(|byte| **byte == 0)
        .for_each(|byte| *byte = 1);
    let literal = projection(&literal_page).encode();
    assert!(
        literal.len() >= wire.len() + free - 8,
        "{} vs {}",
        literal.len(),
        wire.len()
    );
    assert_eq!(decode(&wire), Ok(gapped));
}

#[test]
fn the_elided_run_saves_exactly_its_length_less_one_length_prefix() {
    let literal = dense(4_096);
    let mut gapped = literal.clone();
    gapped[1_000..3_000].fill(0);
    let literal_wire = projection(&literal).encode();
    let gapped_wire = projection(&gapped).encode();
    assert_eq!(literal_wire.len() - gapped_wire.len(), 2_000 - 8);
    assert_eq!(decode(&gapped_wire), Ok(projection(&gapped)));
    assert_eq!(decode(&literal_wire), Ok(projection(&literal)));
}

#[test]
fn a_gap_frame_that_no_encoder_writes_is_refused() {
    let head = [9_u8; 4];
    let tail = [8_u8; 4];
    let restored = read(&gapped_wire(4 + 16 + 4, &head, &tail)).unwrap();
    assert_eq!(restored.bytes(), [&head[..], &[0; 16], &tail[..]].concat());
    let mut with_trailing = gapped_wire(4 + 16 + 4, &head, &tail);
    with_trailing.push(0);
    for (wire, why) in [
        (
            gapped_wire(4 + 15 + 4, &head, &tail),
            "a gap below the elision minimum",
        ),
        (gapped_wire(7, &head, &tail), "parts longer than the frame"),
        (
            gapped_wire(MAXIMUM_GAPPED_FRAME_BYTES + 1, &head, &tail),
            "a frame larger than any inline page",
        ),
        (with_trailing, "trailing bytes after tail"),
    ] {
        let mut storage = CountingStorage::default();
        let mut remaining_gap = MAXIMUM_GAPPED_FRAME_BYTES;
        let result = read_frame(&wire, &[], None, &mut 0, &mut remaining_gap, &mut storage);
        assert!(
            matches!(
                result,
                Err(PhysicalRecoveryDecodeFailure::Projection(
                    PhysicalRecoveryProjectionDenial::InvalidFrame
                        | PhysicalRecoveryProjectionDenial::Malformed
                ))
            ),
            "{why}: {result:?}"
        );
        assert_eq!(storage.requests, 0, "{why} must refuse before allocating");
    }
}

#[test]
fn edge_case_frames_elide_and_restore_at_exact_boundaries() {
    assert!(elide_zero_gap(&[]).is_none());
    let all_zero = vec![0_u8; 32];
    let gap = elide_zero_gap(&all_zero).unwrap();
    assert_eq!((gap.head.len(), gap.tail.len()), (0, 0));
    assert_eq!(
        read(&gapped_wire(32, gap.head, gap.tail)).unwrap().bytes(),
        all_zero.as_slice()
    );
    let at_start = [&vec![0_u8; 16][..], &[1, 2, 3]].concat();
    let gap = elide_zero_gap(&at_start).unwrap();
    assert_eq!((gap.head, gap.tail), (&[][..], &[1, 2, 3][..]));
    let at_end = [&[1, 2, 3][..], &vec![0_u8; 16]].concat();
    let gap = elide_zero_gap(&at_end).unwrap();
    assert_eq!((gap.head, gap.tail), (&[1, 2, 3][..], &[][..]));
    assert!(elide_zero_gap(&vec![0_u8; MAXIMUM_GAPPED_FRAME_BYTES]).is_some());
    assert!(elide_zero_gap(&vec![0_u8; MAXIMUM_GAPPED_FRAME_BYTES + 1]).is_none());
}

#[test]
fn repeated_zero_gap_frames_exceeding_gap_budget_refuse_before_amplifying() {
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    let frame_wire = gapped_wire(MAXIMUM_GAPPED_FRAME_BYTES, &[], &[]);
    let frame_count: u64 = 16;
    let mut encoded = Vec::new();
    field(&mut encoded, CURRENT_RECOVERY_PROJECTION_DOMAIN);
    encoded.extend_from_slice(&11_u64.to_le_bytes());
    field(&mut encoded, &root.encode());
    encoded.extend_from_slice(&0_u64.to_le_bytes());
    encoded.push(0);
    encoded.extend_from_slice(&frame_count.to_le_bytes());
    for _ in 0..frame_count {
        field(&mut encoded, &frame_wire);
    }
    for _ in 0..5 {
        encoded.extend_from_slice(&0_u64.to_le_bytes());
    }
    encoded.push(0);
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let decode_limits = PhysicalRecoveryProjectionDecodeLimits {
        frames: frame_count,
        ..limits()
    };
    let mut storage = CountingStorage::default();
    let result = PersistedPhysicalRecoveryProjection::decode_with_storage(
        &encoded,
        decode_limits,
        format,
        &mut storage,
    );
    assert!(matches!(
        result,
        Err(PhysicalRecoveryDecodeFailure::Projection(
            PhysicalRecoveryProjectionDenial::InvalidFrame
        ))
    ));
    let budget = inline_page_gap::gap_budget(encoded.len()) as u64;
    assert!(
        storage.total_bytes <= budget + 4096,
        "allocated {} beyond gap budget {}",
        storage.total_bytes,
        budget
    );
}

#[test]
fn multi_page_sparse_projections_round_trip_across_gap_budget_boundary() {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    for (page_count, page_size) in [(4_usize, MAXIMUM_GAPPED_FRAME_BYTES), (12_usize, 16_384)] {
        let mut page = vec![0_u8; page_size];
        page[..48].fill(0xA5);
        page[page_size - 64..].fill(0x5A);
        let frames = (1..=page_count as u64)
            .map(|page_id| {
                let cell = authority()
                    .page_cell(
                        PhysicalSegmentId::from_raw(1).unwrap(),
                        PhysicalPageId::from_raw(page_id).unwrap(),
                    )
                    .with_page_generation(PhysicalGeneration::from_raw(3).unwrap());
                let artifact = RecordArtifactFile::Segment {
                    segment: 1,
                    generation: 1,
                };
                let coord = RecordFrameCoordinate::new(
                    artifact,
                    (page_id - 1) * page_size as u64,
                    page_size as u32,
                )
                .unwrap();
                PersistedPhysicalRecoveryFrame::new(
                    PersistedPhysicalDataFrameSubject::InlinePage(cell),
                    coord,
                    &page,
                )
                .unwrap()
            })
            .collect();
        let record = PersistedRecordIdentity::new([7; 16], 9).unwrap();
        let root =
            PersistedPhysicalRecoveryRootState::new(page_size as u64, 1, 32, vec![], None, None)
                .unwrap();
        let multi = PersistedPhysicalRecoveryProjection::new(
            11,
            root,
            vec![record],
            frames,
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let encoded = multi.encode();
        let decode_limits = PhysicalRecoveryProjectionDecodeLimits {
            frames: page_count as u64,
            ..limits()
        };
        let decoded =
            PersistedPhysicalRecoveryProjection::decode(&encoded, decode_limits, format).unwrap();
        assert_eq!(decoded, multi);
    }
}

/// Replays the decided vectors of
/// `specs/lean/inline_page_zero_gap/InlinePageZeroGap.lean` on the compiled
/// encoder (`elide_zero_gap`) and decoder (`restored_gap`, `read_frame`).
#[test]
fn zero_gap_matches_lean_conformance_vectors() {
    let zeros = |count: usize| vec![0_u8; count];
    let vec_page = [&[5, 1, 9][..], &zeros(20), &[7, 3]].concat();
    let vec_two_runs = [&[4][..], &zeros(17), &[6], &zeros(18), &[8]].concat();
    let vec_tie = [&[2][..], &zeros(16), &[3], &zeros(16)].concat();
    let vec_short = [&[1][..], &zeros(15), &[1]].concat();
    let split =
        |frame: &[u8]| elide_zero_gap(frame).map(|gap| (gap.head.to_vec(), gap.tail.to_vec()));

    // Vector 1: the page gap is elided, saving 20 - 8 bytes, and round-trips.
    assert_eq!(split(&vec_page), Some((vec![5, 1, 9], vec![7, 3])));
    let wire = gapped_wire(vec_page.len(), &[5, 1, 9], &[7, 3]);
    assert_eq!(read(&wire).unwrap().bytes(), vec_page.as_slice());
    let mut literal = Vec::new();
    field(&mut literal, &vec_page);
    let mut gapped = Vec::new();
    field(&mut gapped, &[5, 1, 9]);
    field(&mut gapped, &[7, 3]);
    assert_eq!(literal.len() - gapped.len(), 12);

    // Vector 2: the longest run wins wherever it is.
    assert_eq!(
        split(&vec_two_runs),
        Some(([&[4][..], &zeros(17), &[6]].concat(), vec![8]))
    );

    // Vector 3: equal runs elide the leftmost.
    assert_eq!(
        split(&vec_tie),
        Some((vec![2], [&[3][..], &zeros(16)].concat()))
    );

    // Vector 4: a 15-byte run stays literal; declared gaps refuse or restore.
    assert_eq!(split(&vec_short), None);
    assert_eq!(restored_gap(17, 1, 1), None);
    assert_eq!(restored_gap(18, 1, 1), Some(16));
    assert_eq!(restored_gap(1, 1, 1), None);
    assert_eq!(restored_gap(MAXIMUM_GAPPED_FRAME_BYTES + 1, 1, 1), None);
}
