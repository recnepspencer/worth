//! Stamping an admitted frame with its WAL basis seals it once, at the page
//! LSN the basis reaches, into the bytes the verifying codec stamp writes, and
//! carries the basis a decode of them would find. Admission reads no frame
//! byte and refuses a frame its encoder built for another target.
use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    certification_crc32c_invocations, decode_data_frame_page_lsn, encode_data_frame_page_lsn,
    DurableFrameKind, PersistedPhysicalRecoveryFrame, PhysicalPageLsn,
    PhysicalRecordFormatDeclaration, RecordArtifactFile,
};

use super::causal_extension_tests::{
    admitted_target, delta, encoded_target, materialized_prior, materialized_prior_for_page,
    unsealed_target,
};
use super::{AdmittedDataFrame, BoundDataFrame, PageWalBasis};
use crate::physical_runtime::durability::{PhysicalDataFrameIdentity, PhysicalDataFrameSubject};

fn stamped(entries: &[(u32, u64)]) -> (PhysicalDataFrameIdentity, PageWalBasis, BoundDataFrame) {
    let (target, prior) = materialized_prior(10);
    let (basis, sealed) =
        PageWalBasis::stamp_frame(prior, delta(entries), admitted_target(target, 10))
            .ok()
            .expect("a strict causal extension is stamped");
    (target, basis, sealed)
}

#[test]
fn stamp_writes_the_codec_stamp_bytes_and_carries_the_basis_they_decode_to() {
    for entries in [
        &[(0, 11)][..],
        &[(0, 11), (1, 12)][..],
        &[(3, 40), (7, 99)][..],
        &[(0, 11), (1, u64::MAX)][..],
    ] {
        let (target, basis, sealed) = stamped(entries);
        let mut separately_encoded = encoded_target(target, 10);
        encode_data_frame_page_lsn(
            &mut separately_encoded,
            DurableFrameKind::InlinePage,
            basis.resulting_page_lsn(),
        )
        .expect("the codec stamps the same frame");
        assert_eq!(
            sealed.bytes(),
            separately_encoded.as_slice(),
            "sealed bytes are bit-identical"
        );
        assert_eq!(
            decode_data_frame_page_lsn(sealed.bytes(), DurableFrameKind::InlinePage),
            Ok(basis.resulting_page_lsn()),
            "the carried pageLSN is the decoded pageLSN"
        );
        let last = entries.last().expect("nonempty entries").1;
        assert_eq!(basis.resulting_page_lsn(), PhysicalPageLsn::new(last));
        assert_eq!(
            basis.resulting_payload_digest(),
            <[u8; 32]>::from(Sha256::digest(sealed.bytes())),
            "the carried digest is the digest of the sealed bytes"
        );
    }
}

#[test]
fn admission_and_stamp_of_a_frame_run_exactly_one_checksum_pass() {
    let (target, prior) = materialized_prior(10);
    let lsn = PhysicalPageLsn::new(12);

    let mut codec_only = encoded_target(target, 10);
    let before = certification_crc32c_invocations();
    encode_data_frame_page_lsn(&mut codec_only, DurableFrameKind::InlinePage, lsn).unwrap();
    let codec_stamp = certification_crc32c_invocations() - before;

    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let unsealed = unsealed_target(target, 10);
    let before = certification_crc32c_invocations();
    let frame = AdmittedDataFrame::admit(target, format, unsealed).unwrap();
    let (_, sealed) = PageWalBasis::stamp_frame(prior, delta(&[(0, 11), (1, 12)]), frame)
        .ok()
        .unwrap();
    let admitted_and_stamped = certification_crc32c_invocations() - before;

    assert_eq!(codec_stamp, 2, "the codec stamp verifies, then reseals");
    assert_eq!(
        admitted_and_stamped, 1,
        "the unsealed frame is sealed once, never verified again"
    );
    assert_eq!(sealed.bytes(), codec_only.as_slice());
}

#[test]
fn a_frame_built_for_another_target_is_refused_at_admission() {
    let (target, _) = materialized_prior(10);
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let (other_page, _) = materialized_prior_for_page(2, 10);
    let coordinate = target.coordinate();
    let PhysicalDataFrameSubject::InlinePage(page) = target.subject() else {
        unreachable!("an inline target");
    };
    let shorter = PhysicalDataFrameIdentity::inline_page(
        page,
        coordinate.artifact(),
        coordinate.offset(),
        coordinate.length() - 1,
    )
    .expect("a shorter coordinate of the same page");
    let other_segment = PhysicalDataFrameIdentity::inline_page(
        page,
        RecordArtifactFile::Segment {
            segment: 1,
            generation: 7,
        },
        coordinate.offset(),
        coordinate.length(),
    )
    .expect("the same page in another generation file");

    assert!(AdmittedDataFrame::admit(target, format, unsealed_target(target, 10)).is_some());
    assert!(
        AdmittedDataFrame::admit(other_segment, format, unsealed_target(target, 10)).is_some(),
        "the frame names its page, not its placement"
    );
    for foreign in [other_page, shorter] {
        assert!(
            AdmittedDataFrame::admit(foreign, format, unsealed_target(target, 10)).is_none(),
            "only a frame built for the target is admitted"
        );
    }
}

#[test]
fn a_shared_projection_frame_is_the_copied_one_and_survives_an_unseal() {
    let (target, basis, sealed) = stamped(&[(0, 11)]);
    let shared = PersistedPhysicalRecoveryFrame::shared(
        target.persisted_subject(),
        target.coordinate(),
        sealed.shared_bytes(),
    )
    .expect("a sealed frame is a valid projection frame of its target");
    let copied = PersistedPhysicalRecoveryFrame::new(
        target.persisted_subject(),
        target.coordinate(),
        sealed.bytes(),
    )
    .expect("the copying constructor admits the same frame");
    assert_eq!(shared, copied);
    assert_eq!(
        shared.bytes().as_ptr(),
        sealed.bytes().as_ptr(),
        "not copied"
    );

    // An unseal while the projection holds the bytes writes a private copy:
    // the projection keeps the sealed bytes it was planned from.
    let sealed_bytes = sealed.bytes().to_vec();
    let restored = sealed.unseal(basis.prior().page_lsn());
    assert_eq!(shared.bytes(), sealed_bytes.as_slice());
    assert_eq!(restored.page_lsn(), PhysicalPageLsn::new(10));
    let (_, resealed) = PageWalBasis::stamp_frame(basis.prior(), delta(&[(0, 11)]), restored)
        .ok()
        .expect("the restored frame binds again");
    assert_eq!(resealed.bytes(), sealed_bytes.as_slice());
}

#[test]
fn a_shared_projection_frame_is_refused_where_the_copied_one_is() {
    let (target, _, sealed) = stamped(&[(0, 11)]);
    let mut short = sealed.bytes().to_vec();
    short.pop();
    let mut long = sealed.bytes().to_vec();
    long.push(0);
    for bytes in [short, long] {
        let (subject, coordinate) = (target.persisted_subject(), target.coordinate());
        let copied = PersistedPhysicalRecoveryFrame::new(subject, coordinate, &bytes);
        let shared =
            PersistedPhysicalRecoveryFrame::shared(subject, coordinate, std::sync::Arc::new(bytes));
        assert_eq!(copied, None);
        assert_eq!(shared, None);
    }
    let wrong_segment = worth_store_physical_format::RecordFrameCoordinate::new(
        RecordArtifactFile::Segment {
            segment: 99,
            generation: 1,
        },
        0,
        sealed.bytes().len() as u32,
    )
    .expect("foreign segment coordinate");
    assert_eq!(
        PersistedPhysicalRecoveryFrame::new(
            target.persisted_subject(),
            wrong_segment,
            sealed.bytes()
        ),
        None
    );
    assert_eq!(
        PersistedPhysicalRecoveryFrame::shared(
            target.persisted_subject(),
            wrong_segment,
            sealed.shared_bytes()
        ),
        None
    );
}
