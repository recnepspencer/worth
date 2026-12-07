//! A candidate data frame is admitted with one decode and bound to its WAL
//! range by a restamp that reads no payload byte: the bound bytes are the
//! codec stamp's bytes, the basis is what they decode to, and nothing
//! re-decodes them.
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    certification_crc32c_invocations, decode_data_frame_page_lsn, encode_data_frame_page_lsn,
    encode_inline_page, DurableFrameKind, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalPageId, PhysicalPageLsn, PhysicalRecordFormatDeclaration, PhysicalSegmentId,
    RecordArtifactFile,
};

use super::{PhysicalDataPlanBindingDenial, PreparedFrameDataPlan, PreparedPhysicalDataFrame};
use crate::physical_runtime::durability::{CertifiedPriorPageBasis, PhysicalDataFrameIdentity};

#[test]
fn prepared_frame_admission_decodes_the_frame_once() {
    let (target, format) = inline_target(1);
    let bytes = genesis_frame(target, format);
    let before = certification_crc32c_invocations();
    assert_eq!(
        target.admits_bytes(format, &bytes),
        Some(PhysicalPageLsn::GENESIS)
    );
    let one_admission_decode = certification_crc32c_invocations() - before;

    let before = certification_crc32c_invocations();
    PreparedPhysicalDataFrame::new(target, prior(target), vec![0], bytes, format)
        .unwrap_or_else(|_| panic!("a sealed frame of the target is admitted"));
    let admission = certification_crc32c_invocations() - before;

    assert!(one_admission_decode > 0);
    assert_eq!(admission, one_admission_decode);
}

#[test]
fn prepared_frame_admission_refuses_corrupted_bytes() {
    let (target, format) = inline_target(1);
    let mut bytes = genesis_frame(target, format);
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x10;
    assert!(matches!(
        PreparedPhysicalDataFrame::new(target, prior(target), vec![0], bytes, format),
        Err(PhysicalDataPlanBindingDenial::InvalidFrame)
    ));
}

#[test]
fn prepared_frame_admission_refuses_mismatched_incoming_page_lsn_in_one_decode() {
    let (gen1, format) = inline_target_at(1, 1);
    let (gen2, _) = inline_target_at(1, 2);

    // Measure one single-pass decode cost.
    let genesis_gen1 = genesis_frame(gen1, format);
    let before = certification_crc32c_invocations();
    assert_eq!(
        gen1.admits_bytes(format, &genesis_gen1),
        Some(PhysicalPageLsn::GENESIS)
    );
    let one_decode = certification_crc32c_invocations() - before;

    // 1. Non-genesis incoming LSN against AbsentTarget (expects GENESIS) is refused in 1 decode.
    let mut non_genesis = genesis_gen1.clone();
    encode_data_frame_page_lsn(
        &mut non_genesis,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(7),
    )
    .unwrap();
    let before = certification_crc32c_invocations();
    assert!(matches!(
        PreparedPhysicalDataFrame::new(gen1, prior(gen1), vec![0], non_genesis, format),
        Err(PhysicalDataPlanBindingDenial::InvalidFrame)
    ));
    assert_eq!(certification_crc32c_invocations() - before, one_decode);

    // 2. MaterializedSource(gen=1, page_lsn=20) targeting gen=2:
    let mut source_bytes = genesis_gen1;
    encode_data_frame_page_lsn(
        &mut source_bytes,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(20),
    )
    .unwrap();
    let mat_prior = CertifiedPriorPageBasis::for_materialized_source(gen1, format, &source_bytes)
        .expect("materialized prior");
    assert_eq!(mat_prior.page_lsn(), PhysicalPageLsn::new(20));

    // Genesis (lsn=0) or stale (lsn=10) candidate for gen=2 is refused in 1 decode.
    for wrong_lsn in [PhysicalPageLsn::GENESIS, PhysicalPageLsn::new(10)] {
        let mut candidate = genesis_frame(gen2, format);
        if wrong_lsn != PhysicalPageLsn::GENESIS {
            encode_data_frame_page_lsn(&mut candidate, DurableFrameKind::InlinePage, wrong_lsn)
                .unwrap();
        }
        let before = certification_crc32c_invocations();
        assert!(matches!(
            PreparedPhysicalDataFrame::new(gen2, mat_prior, vec![0], candidate, format),
            Err(PhysicalDataPlanBindingDenial::InvalidFrame)
        ));
        assert_eq!(certification_crc32c_invocations() - before, one_decode);
    }

    // Matching incoming LSN (20) is admitted in 1 decode and binds cleanly.
    let mut matching = genesis_frame(gen2, format);
    encode_data_frame_page_lsn(
        &mut matching,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(20),
    )
    .unwrap();
    let before = certification_crc32c_invocations();
    let frame = PreparedPhysicalDataFrame::new(gen2, mat_prior, vec![0], matching.clone(), format)
        .unwrap_or_else(|_| panic!("matching prior page_lsn is admitted"));
    assert_eq!(certification_crc32c_invocations() - before, one_decode);
    let bound = PreparedFrameDataPlan::new(vec![frame], 1)
        .unwrap_or_else(|_| panic!("valid plan"))
        .bind(lsn_range(21, 22))
        .unwrap_or_else(|_| panic!("strictly advancing range"));
    let [bound_frame] = bound.frames() else {
        panic!("one bound frame");
    };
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
fn bind_runs_no_checksum_pass_and_restores_the_frames_it_refuses() {
    let (first, format) = inline_target(1);
    let (second, _) = inline_target(2);
    let frames = || {
        vec![
            PreparedPhysicalDataFrame::new(
                first,
                prior(first),
                vec![0],
                genesis_frame(first, format),
                format,
            )
            .unwrap_or_else(|_| panic!("admitted")),
            PreparedPhysicalDataFrame::new(
                second,
                prior(second),
                vec![1],
                genesis_frame(second, format),
                format,
            )
            .unwrap_or_else(|_| panic!("admitted")),
        ]
    };
    let plan = PreparedFrameDataPlan::new(frames(), 2).unwrap_or_else(|_| panic!("plan"));
    let before = certification_crc32c_invocations();
    let bound = plan
        .bind(lsn_range(5, 7))
        .unwrap_or_else(|_| panic!("the range covers both frames"));
    assert_eq!(certification_crc32c_invocations() - before, 0);
    for (frame, (target, lsn)) in bound.frames().iter().zip([(first, 5), (second, 6)]) {
        let mut codec = genesis_frame(target, format);
        encode_data_frame_page_lsn(
            &mut codec,
            DurableFrameKind::InlinePage,
            PhysicalPageLsn::new(lsn),
        )
        .unwrap();
        assert_eq!(frame.bytes(), codec.as_slice(), "the codec stamp's bytes");
        assert_eq!(
            decode_data_frame_page_lsn(frame.bytes(), DurableFrameKind::InlinePage),
            Ok(frame.basis().resulting_page_lsn())
        );
    }
    let restored = bound.into_prepared();
    for (frame, target) in restored.frames.iter().zip([first, second]) {
        assert_eq!(frame.frame.bytes(), genesis_frame(target, format));
    }

    let plan = PreparedFrameDataPlan::new(frames(), 2).unwrap_or_else(|_| panic!("plan"));
    let Err((restored, denial)) = plan.bind(lsn_range(5, 6)) else {
        panic!("a range missing an ordinal is refused");
    };
    assert_eq!(denial, PhysicalDataPlanBindingDenial::RedoOrdinalOutOfRange);
    for (frame, target) in restored.frames.iter().zip([first, second]) {
        assert_eq!(frame.frame.bytes(), genesis_frame(target, format));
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

fn genesis_frame(
    target: PhysicalDataFrameIdentity,
    format: PhysicalRecordFormatDeclaration,
) -> Vec<u8> {
    let crate::physical_runtime::durability::PhysicalDataFrameSubject::InlinePage(page) =
        target.subject()
    else {
        panic!("hot-path proofs use inline pages");
    };
    genesis_bytes(page, format)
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
