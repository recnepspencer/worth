//! A retained candidate copy is proved against the submitted bytes
//! themselves: a faithful copy costs no checksum pass, and a copy whose
//! CRC32C collides with the submitted frame is still refused.
use worth_store_buffer_pool::ForegroundWriteAllocationGrant;
use worth_store_physical_format::{certification_crc32c_invocations, durable_artifact_checksum};

use super::super::*;
use super::allocation_authority::{publication_allocation, test_pool};
use super::{declared_inline_frames, segment_coordinate, PreEffectFailure};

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
