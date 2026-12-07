//! A canonical redo member writes its inline page frame without the page's
//! zero gap, and the member decoder restores the page byte-identical to what
//! the data plan wrote, or refuses the member.
use super::{encode, RedoRecord};
use crate::physical_runtime::durability::{PhysicalDataFrameIdentity, PhysicalRedoTargetClaim};
use sha2::{Digest, Sha256};
use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::LogSequenceNumber;
use worth_store_physical_format::{
    decode_canonical_redo_v3, encode_inline_page, inspect_inline_page, CanonicalRedoWireDenial,
    InlineRecordAppend, PersistedPhysicalDataFrameSubject, PersistedPhysicalRecoveryFrame,
    PersistedPhysicalRecoveryProjection, PersistedPhysicalRecoveryRootState,
    PersistedRecordIdentity, PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId,
    PhysicalRecordFormatDeclaration, PhysicalRecordSlot, PhysicalRecoveryProjectionDecodeLimits,
    PhysicalSegmentId, RecordArtifactFile,
};

const LSN: u64 = 41;
const RECORD_BYTES: usize = 2_800;

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

/// One small record appended to a fresh inline page, as an ordinary
/// journal commit places it.
fn member() -> (
    [RedoRecord; 1],
    PersistedPhysicalRecoveryProjection,
    Vec<u8>,
) {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).unwrap();
    let page_id = PhysicalPageId::from_raw(2).unwrap();
    let generation = PhysicalGeneration::from_raw(3).unwrap();
    let page = authority
        .page_cell(segment, page_id)
        .with_page_generation(generation);
    let slot = authority
        .slot_cell(segment, page_id, PhysicalRecordSlot::from_raw(1).unwrap())
        .with_slot_generation(generation);
    let record = PersistedRecordIdentity::new([7; 16], 9).unwrap();
    let bytes: Vec<u8> = (0..RECORD_BYTES)
        .map(|index| (index % 253) as u8 + 1)
        .collect();
    let image = encode_inline_page(
        format(),
        page,
        &[InlineRecordAppend::new(record, slot, &bytes)],
    )
    .unwrap();
    let artifact = RecordArtifactFile::Segment {
        segment: 1,
        generation: 1,
    };
    let target =
        PhysicalDataFrameIdentity::inline_page(page, artifact, 0, image.len() as u32).unwrap();
    let claim = PhysicalRedoTargetClaim::new(target, Sha256::digest(&image).into());
    let frame = PersistedPhysicalRecoveryFrame::new(
        PersistedPhysicalDataFrameSubject::InlinePage(page),
        target.coordinate(),
        &image,
    )
    .unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None).unwrap();
    let projection = PersistedPhysicalRecoveryProjection::new(
        11,
        root,
        vec![record],
        vec![frame],
        vec![],
        vec![],
        vec![],
    )
    .unwrap();
    let records = [RedoRecord {
        ordinal: 0,
        lsn: LogSequenceNumber::new(LSN),
        targets: CanonicalVec::try_from_sorted(vec![claim]).unwrap(),
        bytes,
        source_copy: None,
    }];
    (records, projection, image)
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

fn longest_zero_run(bytes: &[u8]) -> usize {
    let (mut longest, mut run) = (0, 0);
    for byte in bytes {
        run = if *byte == 0 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

#[test]
fn an_inline_page_frame_rides_the_member_without_its_gap_and_restores_exactly() {
    let (records, projection, image) = member();
    let free = inspect_inline_page(format(), &image).unwrap().free_bytes() as usize;
    let encoded = encode(&records, &projection);
    // The page's free gap is the bulk of the image; the member no longer
    // carries any zero run that long.
    assert!(free > image.len() / 2, "free gap {free} of {}", image.len());
    assert!(
        longest_zero_run(&encoded) < free,
        "member {} bytes still carries the {free}-byte gap",
        encoded.len()
    );
    assert_eq!(decode(&encoded), Ok(projection));
}

#[test]
fn a_gapped_page_restoring_other_bytes_refuses_the_member() {
    let (records, projection, image) = member();
    let mut encoded = encode(&records, &projection);
    // Damage the page's record bytes that follow the elided gap: the
    // restored page no longer matches its target's resulting digest.
    let tail = &image[image.len() - 64..];
    let at = encoded
        .windows(64)
        .rposition(|window| window == tail)
        .expect("the member carries the page tail");
    encoded[at] ^= 0xff;
    assert_eq!(
        decode(&encoded),
        Err(CanonicalRedoWireDenial::InvalidRecoveryProjection)
    );
}
