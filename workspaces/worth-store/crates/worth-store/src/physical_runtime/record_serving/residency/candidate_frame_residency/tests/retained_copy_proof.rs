//! A retained candidate copy is proved against the submitted bytes
//! themselves: a faithful copy costs no checksum pass, and a copy whose
//! CRC32C collides with the submitted frame is still refused. A WAL-bound
//! data frame's basis digest is the proved resident copy's SHA-256, so
//! staging carries it instead of hashing the copy again.
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_store_buffer_pool::{
    ForegroundWriteAllocationGrant, PhysicalOperationAllocationScope, PhysicalResidencyLimits,
    PhysicalResidencyPool, PhysicalResidencyPoolOwner, PhysicalSpeculativeWorkKind,
};
use worth_store_physical_format::store_namespace::{
    ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    append_unsealed_inline_records, certification_crc32c_invocations, durable_artifact_checksum,
    InlineRecordAppend, PersistedRecordIdentity, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalPageId, PhysicalRecordFormatDeclaration, PhysicalRecordSlot, PhysicalSegmentId,
};

use super::super::stage_progression::StagedCandidateFrameDenial;
use super::super::*;
use super::allocation_authority::{publication_allocation, test_pool};
use super::{
    declared_inline_frames, segment_coordinate, BoundedCandidateFramePublisher,
    CandidateFrameCounterCells, PreEffectFailure,
};
use crate::physical_runtime::durability::{
    CertifiedPriorPageBasis, PhysicalDataFrameIdentity, PreparedPhysicalDataFrame,
    PreparedPhysicalDataPlan, WalBoundPhysicalDataPlan,
};

/// A page-sized frame, the size the WAL-first foreground stages per commit.
const PAGE_FRAME_BYTES: u32 = 16_384;

/// A nonzero pattern whose linear CRC32C is zero: XOR-ing it into any frame
/// at any offset leaves the frame's CRC32C unchanged.
const CRC32C_NULL_DELTA: [u8; 5] = [0x01, 0x03, 0x83, 0x6b, 0xf2];

#[test]
fn faithful_retained_copy_is_proved_without_a_checksum_pass() {
    let pool = test_pool(105);
    let allocation = publication_allocation(&pool);
    let mut session = retaining_session(&allocation, Retention::Faithful);
    let submitted = page_frame();
    let before = certification_crc32c_invocations();
    let retained = session.retain_submitted_frame::<()>(page_frame());
    let invocations = certification_crc32c_invocations() - before;
    let Ok((resident, expectation, frame)) = retained else {
        panic!("a faithful resident copy is admitted");
    };
    assert_eq!(invocations, 0, "proving a faithful copy runs no CRC32C");
    assert_eq!(resident.bytes(), submitted.bytes());
    assert_eq!(frame, submitted);
    assert_eq!(expectation.frame_bytes(), u64::from(PAGE_FRAME_BYTES));
}

#[test]
fn retained_copy_with_a_colliding_checksum_is_refused_before_any_store_effect() {
    let pool = test_pool(106);
    let allocation = publication_allocation(&pool);
    let mut session = retaining_session(&allocation, Retention::ChecksumColliding);
    let submitted = page_frame();
    let colliding = colliding_copy(submitted.bytes());
    assert_ne!(colliding, submitted.bytes());
    assert_eq!(
        durable_artifact_checksum(&colliding),
        durable_artifact_checksum(submitted.bytes()),
        "the forged copy carries the submitted frame's CRC32C"
    );
    let mut writes = 0;
    let failure = session
        .write_frame(page_frame(), &mut |_| -> Result<
            CandidateFramePhysicalWrite,
            PreEffectFailure,
        > {
            writes += 1;
            panic!("retained-copy proof must precede the physical effect")
        })
        .unwrap_err();
    assert!(matches!(
        failure,
        CandidateFrameWriteFailure::Contract {
            violation: CandidateFrameContractViolation::RetainedFrameBytesChanged,
            posture: CandidateFrameFailurePosture::ProvenNoEffect,
        }
    ));
    assert_eq!(writes, 0);
}

#[test]
fn a_wal_bound_frames_basis_digest_is_its_proved_resident_copys_sha256() {
    let plan = bound_page_plan();
    let frame = &plan.frames().unwrap()[0];
    let target = frame.basis().target().coordinate();
    let coordinate = CandidateFrameCoordinate::new(target.artifact(), target.offset());
    let declaration = || {
        CandidateFrameSet::new(
            1,
            vec![CandidateFrameDeclaration::new(
                CandidateFrameRole::InlinePage,
                coordinate,
                frame.bytes().len() as u32,
            )
            .unwrap()],
        )
        .unwrap()
    };

    // Real bounded residency publisher sized for the 16 KiB page.
    let (pool, publisher) = page_bounded_publisher(107);
    let allocation = publication_allocation(&pool);
    let mut session =
        StoreCandidateFramePublicationSession::begin(&publisher, &allocation, declaration())
            .unwrap();
    let before = certification_crc32c_invocations();
    let Ok(staged) = session.stage_wal_bound_frame(CandidateFrameRole::InlinePage, frame) else {
        panic!("a faithful resident copy is staged");
    };
    let invocations = certification_crc32c_invocations() - before;
    assert_eq!(invocations, 0, "stage_wal_bound_frame runs no CRC32C");
    assert_eq!(staged.frame.coordinate(), target);
    assert_eq!(staged.frame.bytes(), frame.bytes());
    assert_eq!(
        staged.payload_digest,
        <[u8; 32]>::from(Sha256::digest(staged.frame.bytes())),
        "the carried digest matches the SHA-256 of the proved resident copy"
    );

    // Negative twin: a colliding retained copy is refused through stage_wal_bound_frame.
    let mut forged = StoreCandidateFramePublicationSession::begin(
        &RetainingPublisher(Retention::ChecksumColliding),
        &allocation,
        declaration(),
    )
    .unwrap();
    let Err(denied) = forged.stage_wal_bound_frame(CandidateFrameRole::InlinePage, frame) else {
        panic!("a colliding retained copy must be refused");
    };
    assert!(matches!(
        denied,
        StagedCandidateFrameDenial::Contract(
            CandidateFrameContractViolation::RetainedFrameBytesChanged
        )
    ));
}

fn page_bounded_publisher(
    identity_byte: u8,
) -> (PhysicalResidencyPool, BoundedCandidateFramePublisher) {
    let bytes = NonZeroU64::new(u64::from(PAGE_FRAME_BYTES) * 2).unwrap();
    let operation =
        PhysicalResidencyPool::candidate_batch_operation_bytes(NonZeroUsize::MIN).unwrap();
    let frames = NonZeroU32::new(4).unwrap();
    let limits = PhysicalResidencyLimits::builder()
        .total_bytes(NonZeroU64::new(bytes.get() * 3 + operation.get()).unwrap())
        .resident_bytes(bytes)
        .metadata_bytes(bytes)
        .frame_entries(frames)
        .pinned_frames(frames)
        .pin_leases(frames)
        .dirty_frames(frames)
        .dirty_replacement_bytes(bytes)
        .operation_bytes(operation)
        .scope_bytes(PhysicalOperationAllocationScope::ForegroundRead, operation)
        .scope_bytes(PhysicalOperationAllocationScope::ForegroundWrite, operation)
        .scope_bytes(PhysicalOperationAllocationScope::Recovery, operation)
        .scope_bytes(PhysicalOperationAllocationScope::Scrub, operation)
        .scope_bytes(PhysicalOperationAllocationScope::Maintenance, operation)
        .scope_bytes(PhysicalOperationAllocationScope::Verification, operation)
        .scope_bytes(PhysicalOperationAllocationScope::Blob, operation)
        .speculative_frames(PhysicalSpeculativeWorkKind::Prefetch, frames)
        .speculative_frames(PhysicalSpeculativeWorkKind::ReadAhead, frames)
        .speculative_frames(PhysicalSpeculativeWorkKind::WriteBehind, frames)
        .admit(NonZeroU64::MIN)
        .unwrap();
    let store = StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([identity_byte; 16]).unwrap(),
    )
    .published_identity();
    let (pool, candidate_clean, _) = PhysicalResidencyPoolOwner::open(store, limits)
        .unwrap()
        .into_parts();
    let publisher = BoundedCandidateFramePublisher::new(
        pool.clone(),
        Arc::new(CandidateFrameCounterCells::default()),
        Arc::new(candidate_clean),
    );
    (pool, publisher)
}

/// One stamped inline page, admitted and bound by the real data plan.
fn bound_page_plan() -> WalBoundPhysicalDataPlan {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let page = authority
        .page_cell(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(1).unwrap(),
        )
        .with_page_generation(PhysicalGeneration::from_raw(1).unwrap());
    let slot = authority
        .slot_cell(
            page.segment_id(),
            page.page_id(),
            PhysicalRecordSlot::from_raw(1).unwrap(),
        )
        .with_slot_generation(PhysicalGeneration::from_raw(1).unwrap());
    let record = PersistedRecordIdentity::new([9; 16], 1).unwrap();
    let payload = vec![0x5a; 900];
    let (unsealed, _) = append_unsealed_inline_records(
        format,
        page,
        None,
        &[InlineRecordAppend::new(record, slot, &payload)],
    )
    .unwrap();
    let artifact = segment_coordinate(0).artifact();
    let target =
        PhysicalDataFrameIdentity::inline_page(page, artifact, 0, unsealed.len() as u32).unwrap();
    let prior = CertifiedPriorPageBasis::for_unmaterialized_target(target);
    let frame = PreparedPhysicalDataFrame::new(target, prior, vec![0], unsealed, format).unwrap();
    let range = WalLsnRange::new(LogSequenceNumber::new(7), LogSequenceNumber::new(8)).unwrap();
    match PreparedPhysicalDataPlan::new(vec![frame], 1)
        .unwrap()
        .bind(range)
    {
        Ok(bound) => bound,
        Err(_) => panic!("the admitted page binds"),
    }
}

fn page_frame() -> CandidateFrame {
    let bytes = (0..PAGE_FRAME_BYTES)
        .map(|index| (index.wrapping_mul(31) ^ (index >> 7)) as u8)
        .collect();
    CandidateFrame::new(CandidateFrameRole::InlinePage, segment_coordinate(0), bytes)
}

fn colliding_copy(bytes: &[u8]) -> Vec<u8> {
    let mut copy = bytes.to_vec();
    let offset = copy.len() / 2;
    for (byte, delta) in copy[offset..].iter_mut().zip(CRC32C_NULL_DELTA) {
        *byte ^= delta;
    }
    copy
}

fn retaining_session(
    allocation: &ForegroundWriteAllocationGrant,
    retention: Retention,
) -> StoreCandidateFramePublicationSession<'_> {
    StoreCandidateFramePublicationSession::begin(
        &RetainingPublisher(retention),
        allocation,
        declared_inline_frames(&[(0, PAGE_FRAME_BYTES)]),
    )
    .unwrap()
}

/// How the residency session copies a submitted frame.
#[derive(Clone, Copy)]
enum Retention {
    Faithful,
    ChecksumColliding,
}

struct RetainingPublisher(Retention);

impl CandidateFramePublicationPort for RetainingPublisher {
    fn begin<'allocation>(
        &self,
        _: &'allocation ForegroundWriteAllocationGrant,
        _: &CandidateFrameSet,
    ) -> Result<Box<dyn CandidateFrameResidencySession + 'allocation>, RecordAppendDenial> {
        Ok(Box::new(RetainingSession(self.0)))
    }
}

struct RetainingSession(Retention);

impl CandidateFrameResidencySession for RetainingSession {
    fn retain(
        &mut self,
        frame: &CandidateFrame,
    ) -> Result<Box<dyn ResidentCandidateFrame>, RecordAppendDenial> {
        let bytes = match self.0 {
            Retention::Faithful => frame.bytes().to_vec(),
            Retention::ChecksumColliding => colliding_copy(frame.bytes()),
        };
        Ok(Box::new(RetainedCopy {
            role: frame.role(),
            coordinate: frame.coordinate(),
            bytes,
        }))
    }
}

struct RetainedCopy {
    role: CandidateFrameRole,
    coordinate: CandidateFrameCoordinate,
    bytes: Vec<u8>,
}

impl ResidentCandidateFrame for RetainedCopy {
    fn store_identity(&self) -> worth_store_physical_format::store_namespace::StableStoreIdentity {
        unreachable!("retained-copy proof precedes Store settlement")
    }
    fn role(&self) -> CandidateFrameRole {
        self.role
    }
    fn coordinate(&self) -> CandidateFrameCoordinate {
        self.coordinate
    }
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn discard(self: Box<Self>) -> Result<(), RecordAppendDenial> {
        Ok(())
    }
    fn into_dirty(
        self: Box<Self>,
    ) -> Result<worth_store_buffer_pool::DirtyPhysicalFrame, RecordAppendDenial> {
        unreachable!("retained-copy proof precedes residency transfer")
    }
    fn publish_clean(
        self: Box<Self>,
        _settlement: CandidateFrameResidencySettlement,
    ) -> Result<CandidateFrameWriteCompletion, RecordAppendDenial> {
        unreachable!("retained-copy proof precedes clean publication")
    }
}
