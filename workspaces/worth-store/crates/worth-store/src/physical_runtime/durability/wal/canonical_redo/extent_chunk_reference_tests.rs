//! A canonical redo member carries an extent record's bytes once: its chunk
//! frames refer to the record, and the member decoder restores frames
//! byte-identical to what the data plan wrote, or refuses the member.
use super::{encode, RedoRecord};
use crate::physical_runtime::durability::{PhysicalDataFrameIdentity, PhysicalRedoTargetClaim};
use sha2::{Digest, Sha256};
use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::LogSequenceNumber;
use worth_store_physical_format::{
    decode_canonical_redo_v3, prepare_extent_chunk, CanonicalRedoWireDenial,
    CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, ExtentArenaId, ExtentArenaRange,
    ExtentChunkCoordinate, PersistedPhysicalDataFrameSubject, PersistedPhysicalRecoveryFrame,
    PersistedPhysicalRecoveryProjection, PersistedPhysicalRecoveryRootState,
    PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalRecordFormatDeclaration, PhysicalRecoveryProjectionDecodeLimits, RecordArtifactFile,
};

/// One record split over a full chunk and a partial one, as the data plan
/// frames a canonical commit larger than one page.
const RECORD_BYTES: usize = 20_000;
const CHUNK_PAYLOAD_BYTES: usize = 16_272;
const LSN: u64 = 41;

struct Member {
    records: [RedoRecord; 1],
    projection: PersistedPhysicalRecoveryProjection,
}

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

/// A member whose chunk frames frame `framed` while its record holds
/// `record`: equal bytes for an ordinary commit.
fn member(record_bytes: &[u8], framed: &[u8]) -> Member {
    let record = PersistedRecordIdentity::new([7; 16], 9).unwrap();
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(3).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(4).unwrap());
    let range = ExtentArenaRange::new(ExtentArenaId::new(2).unwrap(), 0, 53_248).unwrap();
    let artifact = RecordArtifactFile::ExtentArena { arena: 2 };
    let (mut frames, mut claims, mut offset) = (Vec::new(), Vec::new(), 0_u64);
    for (index, payload) in framed.chunks(CHUNK_PAYLOAD_BYTES).enumerate() {
        let logical_offset = (index * CHUNK_PAYLOAD_BYTES) as u64;
        let ordinal = index as u32 + 1;
        let chunk = ExtentChunkCoordinate::new(
            record,
            extent,
            RECORD_BYTES as u64,
            logical_offset,
            ordinal,
        )
        .unwrap();
        let mut unsealed = prepare_extent_chunk(format(), chunk, payload.len()).unwrap();
        unsealed.payload_mut().copy_from_slice(payload);
        let bytes = unsealed.seal();
        let length = bytes.len() as u32;
        let target =
            PhysicalDataFrameIdentity::extent_chunk(chunk, artifact, offset, length, range)
                .unwrap();
        claims.push(PhysicalRedoTargetClaim::new(
            target,
            Sha256::digest(&bytes).into(),
        ));
        frames.push(
            PersistedPhysicalRecoveryFrame::new(
                PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
                target.coordinate(),
                &bytes,
            )
            .unwrap(),
        );
        offset += u64::from(length);
    }
    let placement =
        DurableExtentRecordPlacement::legacy_unknown(record, extent, RECORD_BYTES as u64, range)
            .unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    let projection = PersistedPhysicalRecoveryProjection::new(
        11,
        root,
        vec![record],
        frames,
        vec![CurrentPhysicalRecordPlacement::Extent(placement)],
        vec![],
        vec![],
    )
    .unwrap();
    let records = [RedoRecord {
        ordinal: 0,
        lsn: LogSequenceNumber::new(LSN),
        targets: CanonicalVec::try_from_sorted(claims).unwrap(),
        bytes: record_bytes.to_vec(),
        source_copy: None,
    }];
    Member {
        records,
        projection,
    }
}

/// Aperiodic bytes, so any 64 of them occur once in the record.
fn record_bytes() -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..RECORD_BYTES)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn decode(bytes: &[u8]) -> Result<PersistedPhysicalRecoveryProjection, CanonicalRedoWireDenial> {
    let limits = PhysicalRecoveryProjectionDecodeLimits {
        frames: 4,
        record_identities: 4,
        placements: 4,
        segment_updates: 4,
        manifests: 4,
        total_entries: 12,
        inline_allocations: 4,
    };
    decode_canonical_redo_v3(bytes, LSN, LSN + 1, 4, None, limits, format())
        .map(|(_, projection)| projection)
}

/// How many times the member carries the 64 record bytes at `at`.
fn carried(encoded: &[u8], record: &[u8], at: usize) -> usize {
    let window = &record[at..at + 64];
    encoded.windows(64).filter(|bytes| *bytes == window).count()
}

/// Bytes the member saves against writing every frame literally.
fn referenced_savings(member: &Member) -> usize {
    let records = |index: usize| {
        member
            .records
            .get(index)
            .map(|record| record.bytes.as_slice())
    };
    let referenced = member.projection.encode_in_redo_member(
        worth_store_physical_format::RedoMemberRecords::new(&records),
    );
    member.projection.encode().len() - referenced.len()
}

#[test]
fn extent_record_bytes_ride_the_member_once_and_restore_exactly() {
    let bytes = record_bytes();
    let member = member(&bytes, &bytes);
    let encoded = encode(&member.records, &member.projection);
    assert_eq!(
        referenced_savings(&member),
        RECORD_BYTES,
        "each chunk frame refers to its record slice instead of repeating it"
    );
    for at in [0, CHUNK_PAYLOAD_BYTES, RECORD_BYTES - 64] {
        assert_eq!(carried(&encoded, &bytes, at), 1, "record bytes at {at}");
    }
    assert_eq!(decode(&encoded), Ok(member.projection));
}

#[test]
fn a_frame_that_differs_from_its_record_is_written_literally() {
    let bytes = record_bytes();
    let mut framed = bytes.clone();
    framed[RECORD_BYTES - 1] ^= 0xff;
    let member = member(&bytes, &framed);
    let encoded = encode(&member.records, &member.projection);
    assert_eq!(
        referenced_savings(&member),
        CHUNK_PAYLOAD_BYTES,
        "only the chunk equal to its record slice refers to it"
    );
    assert_eq!(carried(&encoded, &bytes, 0), 1);
    assert_eq!(carried(&encoded, &bytes, CHUNK_PAYLOAD_BYTES), 2);
    assert_eq!(decode(&encoded), Ok(member.projection));
}

#[test]
fn a_reference_restoring_other_bytes_refuses_the_member() {
    let bytes = record_bytes();
    let member = member(&bytes, &bytes);
    let mut encoded = encode(&member.records, &member.projection);
    // Damage the record itself: the restored frames no longer match their
    // targets' resulting digests.
    let at = encoded
        .windows(64)
        .position(|window| window == &bytes[1_000..1_064])
        .expect("the member carries the record");
    encoded[at] ^= 0xff;
    assert_eq!(
        decode(&encoded),
        Err(CanonicalRedoWireDenial::InvalidRecoveryProjection)
    );
}
