//! An extent chunk frame that refers to its record slice is restored only
//! from the member that carries that record, exactly as written.
use super::*;
use crate::{
    prepare_extent_chunk, CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement,
    ExtentArenaId, ExtentArenaRange, ExtentChunkCoordinate, PhysicalRecordFormatDeclaration,
};

const RECORD_BYTES: usize = 3_000;

fn record_bytes() -> Vec<u8> {
    (0..RECORD_BYTES).map(|index| (index % 249) as u8).collect()
}

/// One extent record framed by one chunk carrying all of `record`.
fn projection(record: &[u8]) -> PersistedPhysicalRecoveryProjection {
    let identity = PersistedRecordIdentity::new([7; 16], 9).unwrap();
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(3).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(4).unwrap());
    let chunk = ExtentChunkCoordinate::new(identity, extent, record.len() as u64, 0, 1).unwrap();
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let mut frame = prepare_extent_chunk(format, chunk, record.len()).unwrap();
    frame.payload_mut().copy_from_slice(record);
    let frame = frame.seal();
    let artifact = RecordArtifactFile::ExtentArena { arena: 2 };
    let coordinate = RecordFrameCoordinate::new(artifact, 0, frame.len() as u32).unwrap();
    let range = ExtentArenaRange::new(ExtentArenaId::new(2).unwrap(), 0, 53_248).unwrap();
    let placement =
        DurableExtentRecordPlacement::legacy_unknown(identity, extent, record.len() as u64, range)
            .unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    PersistedPhysicalRecoveryProjection::new(
        11,
        root,
        vec![identity],
        vec![PersistedPhysicalRecoveryFrame::new(
            PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
            coordinate,
            &frame,
        )
        .unwrap()],
        vec![CurrentPhysicalRecordPlacement::Extent(placement)],
        vec![],
        vec![],
    )
    .unwrap()
}

fn limits() -> PhysicalRecoveryProjectionDecodeLimits {
    PhysicalRecoveryProjectionDecodeLimits {
        frames: 1,
        record_identities: 1,
        placements: 1,
        segment_updates: 0,
        manifests: 0,
        total_entries: 2,
        inline_allocations: 0,
    }
}

fn decode_in_member(
    bytes: &[u8],
    record: &[u8],
) -> Result<PersistedPhysicalRecoveryProjection, PhysicalRecoveryProjectionDenial> {
    let records = |index: usize| (index == 0).then_some(record);
    PersistedPhysicalRecoveryProjection::decode_in_redo_member_with_storage(
        bytes,
        limits(),
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        RedoMemberRecords::new(&records),
        &mut decode_storage::UnrestrictedDecodeStorage,
    )
    .map_err(decode_storage::projection_denial)
}

#[test]
fn a_member_restores_the_frame_its_record_slice_stands_for() {
    let record = record_bytes();
    let projection = projection(&record);
    let records = |index: usize| (index == 0).then_some(record.as_slice());
    let referenced = projection.encode_in_redo_member(RedoMemberRecords::new(&records));
    assert_eq!(projection.encode().len() - referenced.len(), RECORD_BYTES);
    assert_eq!(decode_in_member(&referenced, &record), Ok(projection));
}

#[test]
fn a_referenced_frame_outside_a_member_holding_its_record_is_refused() {
    let record = record_bytes();
    let projection = projection(&record);
    let records = |index: usize| (index == 0).then_some(record.as_slice());
    let referenced = projection.encode_in_redo_member(RedoMemberRecords::new(&records));
    assert_eq!(
        PersistedPhysicalRecoveryProjection::decode(
            &referenced,
            limits(),
            PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        ),
        Err(PhysicalRecoveryProjectionDenial::InvalidFrame),
        "standalone decoding has no record to restore from"
    );
    assert_eq!(
        decode_in_member(&referenced, &record[..RECORD_BYTES - 1]),
        Err(PhysicalRecoveryProjectionDenial::InvalidFrame),
        "a record of another length is not the chunk's record"
    );
}

/// Replays the exact decided vectors from
/// `specs/lean/redo_extent_chunk_reference/RedoExtentChunkReference.lean`
/// (`vecRecord`, offset 2, length 3, matching vs tampered vs missing/wrong-length).
#[test]
fn extent_chunk_reference_matches_lean_conformance_vectors() {
    let vec_record: [u8; 6] = [3, 20, 37, 54, 71, 88];
    let vec_payload: [u8; 3] = [37, 54, 71];
    let vec_tampered: [u8; 3] = [37, 54, 72];
    let vec_wrong_len: [u8; 5] = [3, 20, 37, 54, 71];

    let build = |payload: &[u8]| {
        let identity = PersistedRecordIdentity::new([7; 16], 9).unwrap();
        let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(PhysicalExtentId::from_raw(3).unwrap())
            .with_extent_generation(PhysicalGeneration::from_raw(4).unwrap());
        let chunk =
            ExtentChunkCoordinate::new(identity, extent, vec_record.len() as u64, 2, 2).unwrap();
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let mut frame = prepare_extent_chunk(format, chunk, payload.len()).unwrap();
        frame.payload_mut().copy_from_slice(payload);
        let frame = frame.seal();
        let artifact = RecordArtifactFile::ExtentArena { arena: 2 };
        let coordinate = RecordFrameCoordinate::new(artifact, 0, frame.len() as u32).unwrap();
        let range = ExtentArenaRange::new(ExtentArenaId::new(2).unwrap(), 0, 53_248).unwrap();
        let placement = DurableExtentRecordPlacement::legacy_unknown(
            identity,
            extent,
            vec_record.len() as u64,
            range,
        )
        .unwrap();
        let root =
            PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
        PersistedPhysicalRecoveryProjection::new(
            11,
            root,
            vec![identity],
            vec![PersistedPhysicalRecoveryFrame::new(
                PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
                coordinate,
                &frame,
            )
            .unwrap()],
            vec![CurrentPhysicalRecordPlacement::Extent(placement)],
            vec![],
            vec![],
        )
        .unwrap()
    };

    let records = |index: usize| (index == 0).then_some(vec_record.as_slice());

    // Vector 1: matching non-zero-offset slice saves exact payload length and round-trips.
    let matching = build(&vec_payload);
    let referenced = matching.encode_in_redo_member(RedoMemberRecords::new(&records));
    assert_eq!(
        matching.encode().len() - referenced.len(),
        vec_payload.len()
    );
    assert_eq!(decode_in_member(&referenced, &vec_record), Ok(matching));

    // Vector 2: tampered payload stays literal (0 bytes saved) and round-trips.
    let tampered = build(&vec_tampered);
    let tampered_wire = tampered.encode_in_redo_member(RedoMemberRecords::new(&records));
    assert_eq!(tampered.encode().len(), tampered_wire.len());
    assert_eq!(decode_in_member(&tampered_wire, &vec_record), Ok(tampered));

    // Vector 3 & 4: missing record and wrong-length record both refuse InvalidFrame.
    assert_eq!(
        PersistedPhysicalRecoveryProjection::decode(
            &referenced,
            limits(),
            PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        ),
        Err(PhysicalRecoveryProjectionDenial::InvalidFrame),
    );
    assert_eq!(
        decode_in_member(&referenced, &vec_wrong_len),
        Err(PhysicalRecoveryProjectionDenial::InvalidFrame),
    );
}

#[test]
fn repeated_record_slice_frames_exceeding_member_record_bytes_refuse_before_amplifying() {
    let record = record_bytes();
    let base = projection(&record);
    let records = |index: usize| (index == 0).then_some(record.as_slice());
    let single = base.encode_in_redo_member(RedoMemberRecords::new(&records));

    // Splice a second identical `ChunkRecordSlice` frame into the wire frames
    // sequence so 2 * RECORD_BYTES of slice payloads would be restored from 1
    // RECORD_BYTES record.
    let read_u64 = |at: &mut usize| -> u64 {
        let value = u64::from_le_bytes(single[*at..*at + 8].try_into().unwrap());
        *at += 8;
        value
    };
    let skip_field = |at: &mut usize| {
        let len = usize::try_from(read_u64(at)).unwrap();
        *at += len;
    };
    let mut at = 0_usize;
    skip_field(&mut at); // domain
    let _ = read_u64(&mut at); // source_root_generation
    skip_field(&mut at); // root_state
    let roster_count = read_u64(&mut at);
    for _ in 0..roster_count {
        skip_field(&mut at);
    }
    assert_eq!(single[at], 0); // Frames variant tag
    at += 1;
    let count_at = at;
    assert_eq!(read_u64(&mut at), 1);
    let frame_start = at;
    skip_field(&mut at);
    let frame_end = at;

    let mut hostile = Vec::with_capacity(single.len() + (frame_end - frame_start));
    hostile.extend_from_slice(&single[..count_at]);
    hostile.extend_from_slice(&2_u64.to_le_bytes());
    hostile.extend_from_slice(&single[frame_start..frame_end]);
    hostile.extend_from_slice(&single[frame_start..frame_end]);
    hostile.extend_from_slice(&single[frame_end..]);

    let mut wide_limits = limits();
    wide_limits.frames = 4;
    let outcome = PersistedPhysicalRecoveryProjection::decode_in_redo_member_with_storage(
        &hostile,
        wide_limits,
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        RedoMemberRecords::new(&records),
        &mut decode_storage::UnrestrictedDecodeStorage,
    );
    assert_eq!(
        outcome.map_err(decode_storage::projection_denial),
        Err(PhysicalRecoveryProjectionDenial::InvalidFrame),
    );
}
