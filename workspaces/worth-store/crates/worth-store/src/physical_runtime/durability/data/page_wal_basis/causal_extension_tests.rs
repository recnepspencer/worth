use worth_proof::CanonicalVec;
use worth_store_physical_format::wal::LogSequenceNumber;
use worth_store_physical_format::{
    decode_data_frame_page_lsn, encode_data_frame_page_lsn, encode_inline_page,
    rebase_inline_page_generation, DurableFrameKind, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalPageId, PhysicalPageLsn, PhysicalRecordFormatDeclaration,
    PhysicalSegmentId, RecordArtifactFile, UnsealedDataFrame,
};

use super::{AdmittedDataFrame, PageWalBasis, PageWalStampDenial, PhysicalRedoLsn};
use crate::physical_runtime::durability::{
    CertifiedPriorPageBasis, PhysicalDataFrameIdentity, PhysicalDataFrameSubject,
};

#[test]
fn bounded_delta_is_a_strict_causal_extension_of_its_certified_prior() {
    let (target, prior) = materialized_prior(10);
    let (basis, _) = PageWalBasis::stamp_frame(
        prior,
        delta(&[(0, 11), (1, 12)]),
        admitted_target(target, 10),
    )
    .ok()
    .expect("a strictly advancing new delta must be admitted");

    assert_eq!(basis.resulting_page_lsn(), PhysicalPageLsn::new(12));
    assert_eq!(basis.delta().len(), 2);
}

#[test]
fn empty_duplicate_regressing_and_lifetime_deltas_are_rejected_before_the_seal() {
    let (target, prior) = materialized_prior(10);
    for entries in [
        &[][..],
        &[(0, 11), (1, 11)][..],
        &[(0, 12), (1, 11)][..],
        &[(0, 4), (1, 11)][..],
    ] {
        let refused = refused_stamp(prior, entries, admitted_target(target, 10));
        assert_eq!(
            refused.seal(PhysicalPageLsn::new(10)).bytes(),
            encoded_target(target, 10).as_slice(),
            "a refused stamp returns the admitted frame unchanged"
        );
    }
}

#[test]
fn stamped_page_lsn_is_the_delta_result_and_prior_identity_cannot_be_substituted() {
    let (target, prior) = materialized_prior(10);
    let (basis, sealed) = PageWalBasis::stamp_frame(
        prior,
        delta(&[(0, 11), (1, 12)]),
        admitted_target(target, 10),
    )
    .ok()
    .expect("the delta decides the stamp");
    assert_eq!(
        decode_data_frame_page_lsn(sealed.bytes(), DurableFrameKind::InlinePage),
        Ok(basis.resulting_page_lsn())
    );
    assert_eq!(sealed.bytes(), encoded_target(target, 12).as_slice());

    for (substituted, admitted_lsn) in [(materialized_prior_for_page(2, 10).1, 10), (prior, 13)] {
        let refused = refused_stamp(
            substituted,
            &[(0, 14), (1, 15)],
            admitted_target(target, admitted_lsn),
        );
        assert_eq!(
            refused.page_lsn(),
            PhysicalPageLsn::new(admitted_lsn),
            "a foreign prior, or a frame admitted at another page LSN, is refused"
        );
    }
}

fn refused_stamp(
    prior: CertifiedPriorPageBasis,
    entries: &[(u32, u64)],
    frame: AdmittedDataFrame,
) -> AdmittedDataFrame {
    match PageWalBasis::stamp_frame(prior, delta(entries), frame) {
        Err((PageWalStampDenial::NotCausalExtension, frame)) => frame,
        Ok(_) => panic!("the stamp must be refused"),
    }
}

pub(super) fn materialized_prior(
    page_lsn: u64,
) -> (PhysicalDataFrameIdentity, CertifiedPriorPageBasis) {
    materialized_prior_for_page(1, page_lsn)
}

pub(super) fn materialized_prior_for_page(
    page_id: u64,
    page_lsn: u64,
) -> (PhysicalDataFrameIdentity, CertifiedPriorPageBasis) {
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let generations = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).expect("segment");
    let page = PhysicalPageId::from_raw(page_id).expect("page");
    let source_page = generations
        .page_cell(segment, page)
        .with_page_generation(PhysicalGeneration::from_raw(1).expect("generation"));
    let target_page = generations
        .page_cell(segment, page)
        .with_page_generation(PhysicalGeneration::from_raw(2).expect("generation"));
    let mut source_bytes = encode_inline_page(format, source_page, &[]).expect("source page");
    encode_data_frame_page_lsn(
        &mut source_bytes,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(page_lsn),
    )
    .expect("source pageLSN");
    let source = PhysicalDataFrameIdentity::inline_page(
        source_page,
        RecordArtifactFile::Segment {
            segment: 1,
            generation: 1,
        },
        0,
        u32::try_from(source_bytes.len()).expect("bounded source page"),
    )
    .expect("source identity");
    let target = PhysicalDataFrameIdentity::inline_page(
        target_page,
        RecordArtifactFile::Segment {
            segment: 1,
            generation: 2,
        },
        0,
        u32::try_from(source_bytes.len()).expect("bounded target page"),
    )
    .expect("target identity");
    let prior = CertifiedPriorPageBasis::for_materialized_source(source, format, &source_bytes)
        .expect("exact source basis");
    (target, prior)
}

pub(super) fn encoded_target(target: PhysicalDataFrameIdentity, page_lsn: u64) -> Vec<u8> {
    let PhysicalDataFrameSubject::InlinePage(page) = target.subject() else {
        panic!("causal extension tests use inline pages");
    };
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let mut bytes = encode_inline_page(format, page, &[]).expect("target page");
    encode_data_frame_page_lsn(
        &mut bytes,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(page_lsn),
    )
    .expect("target pageLSN");
    bytes
}

/// The target page built unsealed at `page_lsn`, as a rewrite builds it:
/// the previous generation's page, sealed at `page_lsn`, rebased onto the
/// target generation.
pub(super) fn unsealed_target(
    target: PhysicalDataFrameIdentity,
    page_lsn: u64,
) -> UnsealedDataFrame {
    let PhysicalDataFrameSubject::InlinePage(page) = target.subject() else {
        panic!("causal extension tests use inline pages");
    };
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let generation = page.generation().get();
    let source_page = PhysicalGenerationAuthority::for_canonical_physical_format()
        .page_cell(page.segment_id(), page.page_id())
        .with_page_generation(PhysicalGeneration::from_raw(generation - 1).expect("generation"));
    let mut source = encode_inline_page(format, source_page, &[]).expect("source page");
    encode_data_frame_page_lsn(
        &mut source,
        DurableFrameKind::InlinePage,
        PhysicalPageLsn::new(page_lsn),
    )
    .expect("source pageLSN");
    rebase_inline_page_generation(format, &source, generation).expect("rebased target page")
}

pub(super) fn admitted_target(
    target: PhysicalDataFrameIdentity,
    page_lsn: u64,
) -> AdmittedDataFrame {
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    AdmittedDataFrame::admit(target, format, unsealed_target(target, page_lsn))
        .expect("an encoded target page is admitted")
}

pub(super) fn delta(entries: &[(u32, u64)]) -> CanonicalVec<PhysicalRedoLsn> {
    CanonicalVec::try_from_sorted(
        entries
            .iter()
            .map(|(ordinal, lsn)| PhysicalRedoLsn::new(*ordinal, LogSequenceNumber::new(*lsn)))
            .collect(),
    )
    .expect("test entries are in canonical ordinal order")
}
