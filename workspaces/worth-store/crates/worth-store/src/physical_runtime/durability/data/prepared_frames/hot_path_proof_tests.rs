//! A candidate data frame is admitted without reading its bytes and sealed
//! once, when its plan binds to a WAL range: the bound bytes are the codec
//! stamp's bytes, the basis is what they decode to, and nothing re-decodes
//! them. A refused or abandoned binding restores the admitted frames.
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    certification_crc32c_invocations, decode_data_frame_page_lsn, encode_data_frame_page_lsn,
    encode_inline_page, encode_unsealed_inline_page, rebase_inline_page_generation,
    DurableFrameKind, PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId,
    PhysicalPageLsn, PhysicalRecordFormatDeclaration, PhysicalSegmentId, RecordArtifactFile,
    UnsealedDataFrame,
};

use super::{PhysicalDataPlanBindingDenial, PreparedFrameDataPlan, PreparedPhysicalDataFrame};
use crate::physical_runtime::durability::{
    CertifiedPriorPageBasis, PhysicalDataFrameIdentity, PhysicalDataFrameSubject,
};

#[test]
fn prepared_frame_admission_reads_no_frame_byte() {
    let (target, format) = inline_target(1);
    let frame = genesis_frame(target, format);
    let before = certification_crc32c_invocations();
    PreparedPhysicalDataFrame::new(target, prior(target), vec![0], frame, format)
        .unwrap_or_else(|_| panic!("an unsealed frame of the target is admitted"));
    assert_eq!(certification_crc32c_invocations() - before, 0);
}

#[test]
fn prepared_frame_admission_refuses_a_frame_built_for_another_target() {
    let (target, format) = inline_target(1);
    let (other, _) = inline_target(2);
    assert!(matches!(
        PreparedPhysicalDataFrame::new(
            target,
            prior(target),
            vec![0],
            genesis_frame(other, format),
            format
        ),
        Err(PhysicalDataPlanBindingDenial::InvalidFrame)
    ));
}

#[test]
fn prepared_frame_admission_refuses_a_mismatched_incoming_page_lsn() {
    let (gen1, format) = inline_target_at(1, 1);
    let (gen2, _) = inline_target_at(1, 2);

    // 1. A non-genesis incoming LSN against an absent target is refused.
    assert!(matches!(
        PreparedPhysicalDataFrame::new(
            gen2,
            prior(gen2),
            vec![0],
            rebased(gen1, 7, format),
            format
        ),
        Err(PhysicalDataPlanBindingDenial::InvalidFrame)
    ));

    // 2. MaterializedSource(gen=1, page_lsn=20) targeting gen=2.
    let source = sealed_at(gen1, 20, format);
    let mat_prior = CertifiedPriorPageBasis::for_materialized_source(gen1, format, &source)
        .expect("materialized prior");
    assert_eq!(mat_prior.page_lsn(), PhysicalPageLsn::new(20));

    // A genesis or stale candidate for gen=2 is refused.
    for candidate in [genesis_frame(gen2, format), rebased(gen1, 10, format)] {
        assert!(matches!(
            PreparedPhysicalDataFrame::new(gen2, mat_prior, vec![0], candidate, format),
            Err(PhysicalDataPlanBindingDenial::InvalidFrame)
        ));
    }

    // The matching incoming LSN (20) is admitted and sealed once at bind.
    let candidate = rebased(gen1, 20, format);
    let before = certification_crc32c_invocations();
    let frame = PreparedPhysicalDataFrame::new(gen2, mat_prior, vec![0], candidate, format)
        .unwrap_or_else(|_| panic!("matching prior page_lsn is admitted"));
    let bound = PreparedFrameDataPlan::new(vec![frame], 1)
        .unwrap_or_else(|_| panic!("valid plan"))
        .bind(lsn_range(21, 22))
        .unwrap_or_else(|_| panic!("strictly advancing range"));
    let passes = certification_crc32c_invocations() - before;
    let [bound_frame] = bound.frames() else {
        panic!("one bound frame");
    };
    assert_eq!(passes, 1, "admission reads nothing and the bind seals once");
    assert_eq!(
        decode_data_frame_page_lsn(bound_frame.bytes(), DurableFrameKind::InlinePage),
        Ok(PhysicalPageLsn::new(21))
    );
    assert_eq!(
        bound_frame.basis().resulting_page_lsn(),
        PhysicalPageLsn::new(21)
    );
}

#[test]
fn bind_seals_each_frame_once_and_restores_the_frames_it_refuses() {
    let (first, format) = inline_target(1);
    let (second, _) = inline_target(2);
    let frames = || {
        [(first, 0), (second, 1)]
            .map(|(target, ordinal)| {
                PreparedPhysicalDataFrame::new(
                    target,
                    prior(target),
                    vec![ordinal],
                    genesis_frame(target, format),
                    format,
                )
                .unwrap_or_else(|_| panic!("admitted"))
            })
            .into()
    };
    let plan = PreparedFrameDataPlan::new(frames(), 2).unwrap_or_else(|_| panic!("plan"));
    let before = certification_crc32c_invocations();
    let bound = plan
        .bind(lsn_range(5, 7))
        .unwrap_or_else(|_| panic!("the range covers both frames"));
    assert_eq!(
        certification_crc32c_invocations() - before,
        2,
        "one seal per frame"
    );
    for (frame, (target, lsn)) in bound.frames().iter().zip([(first, 5), (second, 6)]) {
        assert_eq!(
            frame.bytes(),
            sealed_at(target, lsn, format).as_slice(),
            "the codec stamp's bytes"
        );
        assert_eq!(
            decode_data_frame_page_lsn(frame.bytes(), DurableFrameKind::InlinePage),
            Ok(frame.basis().resulting_page_lsn())
        );
    }
    assert_restored(bound.into_prepared(), [first, second], format);

    let plan = PreparedFrameDataPlan::new(frames(), 2).unwrap_or_else(|_| panic!("plan"));
    let Err((restored, denial)) = plan.bind(lsn_range(5, 6)) else {
        panic!("a range missing an ordinal is refused");
    };
    assert_eq!(denial, PhysicalDataPlanBindingDenial::RedoOrdinalOutOfRange);
    assert_restored(restored, [first, second], format);
}

/// Each restored frame is the admitted genesis frame: unsealed at genesis,
/// and sealing it there again yields the encoder's genesis page.
fn assert_restored(
    plan: PreparedFrameDataPlan,
    targets: [PhysicalDataFrameIdentity; 2],
    format: PhysicalRecordFormatDeclaration,
) {
    for (frame, target) in plan.frames.into_iter().zip(targets) {
        assert_eq!(frame.frame.page_lsn(), PhysicalPageLsn::GENESIS);
        assert_eq!(frame.frame.target(), target);
        let resealed = frame.frame.seal(PhysicalPageLsn::GENESIS);
        assert_eq!(resealed.bytes(), sealed_at(target, 0, format).as_slice());
    }
}

fn inline_target(page_id: u64) -> (PhysicalDataFrameIdentity, PhysicalRecordFormatDeclaration) {
    inline_target_at(page_id, 1)
}

fn inline_target_at(
    page_id: u64,
    generation: u64,
) -> (PhysicalDataFrameIdentity, PhysicalRecordFormatDeclaration) {
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let page = PhysicalGenerationAuthority::for_canonical_physical_format()
        .page_cell(
            PhysicalSegmentId::from_raw(1).expect("segment"),
            PhysicalPageId::from_raw(page_id).expect("page"),
        )
        .with_page_generation(PhysicalGeneration::from_raw(generation).expect("generation"));
    let length = genesis_bytes(page, format).len();
    let target = PhysicalDataFrameIdentity::inline_page(
        page,
        RecordArtifactFile::Segment {
            segment: 1,
            generation,
        },
        (page_id - 1) * length as u64,
        u32::try_from(length).expect("bounded page"),
    )
    .expect("target identity");
    (target, format)
}

fn page_of(target: PhysicalDataFrameIdentity) -> worth_store_physical_format::PageGenerationCell {
    let PhysicalDataFrameSubject::InlinePage(page) = target.subject() else {
        panic!("hot-path proofs use inline pages");
    };
    page
}

fn genesis_frame(
    target: PhysicalDataFrameIdentity,
    format: PhysicalRecordFormatDeclaration,
) -> UnsealedDataFrame {
    encode_unsealed_inline_page(format, page_of(target))
}

/// The target's empty page, sealed at `page_lsn` by the verifying codec.
fn sealed_at(
    target: PhysicalDataFrameIdentity,
    page_lsn: u64,
    format: PhysicalRecordFormatDeclaration,
) -> Vec<u8> {
    let mut bytes = genesis_bytes(page_of(target), format);
    if page_lsn != 0 {
        encode_data_frame_page_lsn(
            &mut bytes,
            DurableFrameKind::InlinePage,
            PhysicalPageLsn::new(page_lsn),
        )
        .unwrap();
    }
    bytes
}

/// `source`'s page sealed at `page_lsn`, rebased onto the next generation.
fn rebased(
    source: PhysicalDataFrameIdentity,
    page_lsn: u64,
    format: PhysicalRecordFormatDeclaration,
) -> UnsealedDataFrame {
    let generation = page_of(source).generation().get() + 1;
    rebase_inline_page_generation(format, &sealed_at(source, page_lsn, format), generation)
        .expect("a rebased page")
}

fn genesis_bytes(
    page: worth_store_physical_format::PageGenerationCell,
    format: PhysicalRecordFormatDeclaration,
) -> Vec<u8> {
    encode_inline_page(format, page, &[]).expect("empty inline page")
}

fn prior(target: PhysicalDataFrameIdentity) -> CertifiedPriorPageBasis {
    CertifiedPriorPageBasis::for_unmaterialized_target(target)
}

fn lsn_range(start: u64, end_exclusive: u64) -> WalLsnRange {
    WalLsnRange::new(
        LogSequenceNumber::new(start),
        LogSequenceNumber::new(end_exclusive),
    )
    .expect("nonempty range")
}
