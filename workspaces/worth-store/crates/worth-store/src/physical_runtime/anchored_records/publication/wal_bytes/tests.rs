//! Compare admission with canonical redo and the actual WAL frame encoder.
use super::*;

#[test]
fn wire_budget_matches_extent_compaction_model_vectors() {
    let empty = MemberWalBudget::new(u64::MAX, 16384, 0);
    let reused = MemberWalBudget::new(u64::MAX, 16384, 1);
    assert_eq!(empty.envelope, 903);
    assert_eq!(reused.envelope, 39373);
    assert_eq!(reused.record_bytes(97, false), 16853);
    assert_eq!(reused.record_bytes(16272, true), 16890);
    assert_eq!(reused.record_bytes(16273, true), 17221);
    let exactly = MemberWalBudget::new(39373 + 16853 + 17221, 16384, 1);
    assert!(exactly.fits(16853, 17221));
    assert!(!exactly.fits(16854, 17221));
}

use crate::physical_runtime::durability::{
    CanonicalRedoRecords, PhysicalDataFrameIdentity, PhysicalRedoTargetClaim,
};
use sha2::{Digest, Sha256};
use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    wal_frame::{encode_wal_frame_v1, WalFrameV1EncodeRequest},
    *,
};

const PAGE: u32 = 16384;
const OLD_SLOTS: u16 = 128;
const LSN: u64 = 41;

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

#[test]
fn wire_budget_bounds_encoded_inline_and_extent_members_over_an_inline_tail() {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = authority
        .segment_cell(PhysicalSegmentId::from_raw(1).unwrap())
        .with_segment_generation(PhysicalGeneration::from_raw(1).unwrap());
    let page = authority
        .page_cell(segment.segment_id(), PhysicalPageId::from_raw(1).unwrap())
        .with_page_generation(PhysicalGeneration::from_raw(2).unwrap());
    let rows: Vec<_> = (1..=OLD_SLOTS + 1)
        .map(|index| {
            let record = PersistedRecordIdentity::new([7; 16], u64::from(index)).unwrap();
            let slot = authority
                .slot_cell(
                    segment.segment_id(),
                    page.page_id(),
                    PhysicalRecordSlot::from_raw(index).unwrap(),
                )
                .with_slot_generation(PhysicalGeneration::from_raw(1).unwrap());
            (record, slot)
        })
        .collect();
    let last = rows.last().unwrap().0;
    let old_tail = rows[(OLD_SLOTS - 1) as usize].0;
    let input: Vec<_> = rows
        .iter()
        .map(|&(record, slot)| InlineRecordAppend::new(record, slot, &[7]))
        .collect();
    let inline = encode_inline_page(format(), page, &input).unwrap();
    assert_eq!(inline.len() as u32, PAGE);
    let target = PhysicalDataFrameIdentity::inline_page(
        page,
        RecordArtifactFile::Segment {
            segment: 1,
            generation: 1,
        },
        0,
        PAGE,
    )
    .unwrap();
    let (claim, frame) = framed(
        target,
        PersistedPhysicalDataFrameSubject::InlinePage(page),
        &inline,
    );
    let routes = rows
        .iter()
        .map(|&(record, slot)| {
            CurrentPhysicalRecordPlacement::Inline(
                DurableInlineRecordPlacement::legacy_unknown(record, segment, page, slot, 16, 1)
                    .unwrap(),
            )
        })
        .collect();
    let allocation = PersistedInlineSegmentAllocation::new(segment, 16, 1).unwrap();
    let inline_root = PersistedPhysicalRecoveryRootState::new(
        4096,
        1,
        32,
        vec![allocation],
        Some(last),
        Some(segment),
    )
    .unwrap();
    let projection = PersistedPhysicalRecoveryProjection::new(
        11,
        inline_root,
        vec![last],
        vec![frame],
        routes,
        vec![],
        vec![],
    )
    .unwrap();
    let inline_bytes = wal_bytes(vec![7], vec![claim], &projection);
    let budget = MemberWalBudget::new(inline_bytes, PAGE, 1);
    assert!(budget.envelope + budget.record_bytes(1, false) >= inline_bytes);
    assert!(MEMBER_ENVELOPE + budget.record_bytes(1, false) < inline_bytes);

    let extent_root =
        PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], Some(old_tail), Some(segment))
            .unwrap();
    let payload = vec![9; PAGE as usize];
    let extent_bytes = extent_bytes(last, extent_root, payload);
    assert!(budget.envelope + budget.record_bytes(u64::from(PAGE), true) >= extent_bytes);
}

fn extent_bytes(
    record: PersistedRecordIdentity,
    root: PersistedPhysicalRecoveryRootState,
    payload: Vec<u8>,
) -> u64 {
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(1).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let range = ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, 32768).unwrap();
    let mut claims = Vec::new();
    let mut frames = Vec::new();
    let chunk_payload = PAGE as usize - EXTENT_CHUNK_HEADER as usize;
    for (index, bytes) in payload.chunks(chunk_payload).enumerate() {
        let chunk = ExtentChunkCoordinate::new(
            record,
            extent,
            payload.len() as u64,
            (index * chunk_payload) as u64,
            index as u32 + 1,
        )
        .unwrap();
        let mut encoding = prepare_extent_chunk(format(), chunk, bytes.len()).unwrap();
        encoding.payload_mut().copy_from_slice(bytes);
        let encoded = encoding.seal();
        let target = PhysicalDataFrameIdentity::extent_chunk(
            chunk,
            RecordArtifactFile::ExtentArena { arena: 1 },
            index as u64 * u64::from(PAGE),
            encoded.len() as u32,
            range,
        )
        .unwrap();
        let (claim, frame) = framed(
            target,
            PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
            &encoded,
        );
        claims.push(claim);
        frames.push(frame);
    }
    let route = CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(record, extent, payload.len() as u64, range)
            .unwrap(),
    );
    let projection = PersistedPhysicalRecoveryProjection::new(
        11,
        root,
        vec![record],
        frames,
        vec![route],
        vec![],
        vec![],
    )
    .unwrap();
    wal_bytes(payload, claims, &projection)
}

fn framed(
    target: PhysicalDataFrameIdentity,
    subject: PersistedPhysicalDataFrameSubject,
    bytes: &[u8],
) -> (PhysicalRedoTargetClaim, PersistedPhysicalRecoveryFrame) {
    (
        PhysicalRedoTargetClaim::new(target, Sha256::digest(bytes).into()),
        PersistedPhysicalRecoveryFrame::new(subject, target.coordinate(), bytes).unwrap(),
    )
}

fn wal_bytes(
    bytes: Vec<u8>,
    claims: Vec<PhysicalRedoTargetClaim>,
    projection: &PersistedPhysicalRecoveryProjection,
) -> u64 {
    let range =
        WalLsnRange::new(LogSequenceNumber::new(LSN), LogSequenceNumber::new(LSN + 1)).unwrap();
    let mut redo = Vec::new();
    CanonicalRedoRecords::from_prepared_records(
        vec![bytes],
        range,
        &[CanonicalVec::try_from_sorted(claims).unwrap()],
        projection,
        &mut redo,
    );
    // The fixed attempt-binding field has a separate encoder and no record
    // entries. Frame the real redo bytes with its fixed-width envelope.
    let mut member = ATTEMPT_BINDING.to_le_bytes().to_vec();
    member.resize(member.len() + ATTEMPT_BINDING as usize, 0);
    member.extend_from_slice(&(redo.len() as u64).to_le_bytes());
    member.extend_from_slice(&redo);
    encode_wal_frame_v1(
        WalFrameV1EncodeRequest::from_segment_identity(
            WalSegmentIdentity::new(1, 1).unwrap(),
            LSN,
            LSN + 1,
            b"member-budget",
            &member,
        )
        .unwrap(),
    )
    .len() as u64
}
