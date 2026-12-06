//! Stamping an admitted frame with its WAL basis writes the bytes the
//! verifying codec stamp writes and carries the basis a decode of them would
//! find, without a checksum pass; untrusted bytes are refused at admission
//! and so never reach the stamp.
use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    certification_crc32c_invocations, decode_data_frame_page_lsn, encode_data_frame_page_lsn,
    DurableFrameKind, PersistedPhysicalRecoveryFrame, PhysicalPageLsn,
    PhysicalRecordFormatDeclaration,
};

use super::causal_extension_tests::{admitted_target, delta, encoded_target, materialized_prior};
use super::{AdmittedDataFrame, PageWalBasis};

#[test]
fn stamp_writes_the_codec_stamp_bytes_and_carries_the_basis_they_decode_to() {
    let (target, prior) = materialized_prior(10);
    for entries in [
        &[(0, 11)][..],
        &[(0, 11), (1, 12)][..],
        &[(3, 40), (7, 99)][..],
        &[(0, 11), (1, u64::MAX)][..],
    ] {
        let mut frame = admitted_target(target, 10);
        let basis = PageWalBasis::stamp_frame(prior, delta(entries), &mut frame)
            .expect("a strict causal extension is stamped");
        let mut separately_encoded = encoded_target(target, 10);
        encode_data_frame_page_lsn(
            &mut separately_encoded,
            DurableFrameKind::InlinePage,
            basis.resulting_page_lsn(),
        )
        .expect("the codec stamps the same frame");
        assert_eq!(
            frame.bytes(),
            separately_encoded.as_slice(),
            "stamped bytes are bit-identical"
        );
        assert_eq!(
            decode_data_frame_page_lsn(frame.bytes(), DurableFrameKind::InlinePage),
            Ok(basis.resulting_page_lsn()),
            "the carried pageLSN is the decoded pageLSN"
        );
        assert_eq!(frame.page_lsn(), basis.resulting_page_lsn());
        let last = entries.last().expect("nonempty entries").1;
        assert_eq!(basis.resulting_page_lsn(), PhysicalPageLsn::new(last));
        assert_eq!(
            basis.resulting_payload_digest(),
            <[u8; 32]>::from(Sha256::digest(frame.bytes())),
            "the carried digest is the digest of the stamped bytes"
        );
    }
}

#[test]
fn stamp_of_an_admitted_frame_runs_no_checksum_pass() {
    let (target, prior) = materialized_prior(10);
    let lsn = PhysicalPageLsn::new(12);

    let mut codec_only = encoded_target(target, 10);
    let before = certification_crc32c_invocations();
    encode_data_frame_page_lsn(&mut codec_only, DurableFrameKind::InlinePage, lsn).unwrap();
    let codec_stamp = certification_crc32c_invocations() - before;

    let mut frame = admitted_target(target, 10);
    let before = certification_crc32c_invocations();
    PageWalBasis::stamp_frame(prior, delta(&[(0, 11), (1, 12)]), &mut frame).unwrap();
    let basis_stamp = certification_crc32c_invocations() - before;

    assert_eq!(codec_stamp, 2, "the codec stamp verifies, then reseals");
    assert_eq!(
        basis_stamp, 0,
        "the admitted frame is restamped, not re-verified"
    );
    assert_eq!(frame.bytes(), codec_only.as_slice());
}

#[test]
fn untrusted_frames_are_refused_at_admission_and_never_reach_the_stamp() {
    let (target, _) = materialized_prior(10);
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("test format");
    let submitted = encoded_target(target, 10);
    let mut corrupted_payload = submitted.clone();
    let middle = corrupted_payload.len() / 2;
    corrupted_payload[middle] ^= 0x40;
    let mut corrupted_checksum = submitted.clone();
    corrupted_checksum[44] ^= 0x01;
    let mut corrupted_page_lsn = submitted.clone();
    corrupted_page_lsn[36] ^= 0x01;
    let truncated = submitted[..submitted.len() - 1].to_vec();
    let mut wrong_kind = submitted.clone();
    wrong_kind[8] = DurableFrameKind::Extent as u8;

    assert!(AdmittedDataFrame::admit(target, format, submitted).is_some());
    for untrusted in [
        corrupted_payload,
        corrupted_checksum,
        corrupted_page_lsn,
        truncated,
        wrong_kind,
    ] {
        assert!(
            AdmittedDataFrame::admit(target, format, untrusted).is_none(),
            "only verified frames are admitted"
        );
    }
}

#[test]
fn a_shared_projection_frame_is_the_copied_one_and_survives_a_restamp() {
    let (target, prior) = materialized_prior(10);
    let mut frame = admitted_target(target, 10);
    let before_stamp = frame.bytes().to_vec();
    let shared = PersistedPhysicalRecoveryFrame::shared(
        target.persisted_subject(),
        target.coordinate(),
        frame.shared_bytes(),
    )
    .expect("an admitted frame is a valid projection frame of its target");
    let copied = PersistedPhysicalRecoveryFrame::new(
        target.persisted_subject(),
        target.coordinate(),
        frame.bytes(),
    )
    .expect("the copying constructor admits the same frame");
    assert_eq!(shared, copied);
    assert_eq!(
        shared.bytes().as_ptr(),
        frame.bytes().as_ptr(),
        "not copied"
    );

    // A restamp while the projection holds the bytes writes a private copy:
    // the projection keeps the bytes it was planned from.
    PageWalBasis::stamp_frame(prior, delta(&[(0, 11)]), &mut frame).unwrap();
    assert_eq!(shared.bytes(), before_stamp.as_slice());
    assert_ne!(frame.bytes(), before_stamp.as_slice());
    assert_eq!(frame.page_lsn(), PhysicalPageLsn::new(11));

    // An unshared frame is restamped in place.
    let unshared = frame.bytes().as_ptr();
    drop(shared);
    frame.restamp(PhysicalPageLsn::new(12));
    assert_eq!(frame.bytes().as_ptr(), unshared);
    assert_eq!(
        decode_data_frame_page_lsn(frame.bytes(), DurableFrameKind::InlinePage),
        Ok(PhysicalPageLsn::new(12))
    );
}

#[test]
fn a_shared_projection_frame_is_refused_where_the_copied_one_is() {
    let (target, _) = materialized_prior(10);
    let frame = admitted_target(target, 10);
    let mut short = frame.bytes().to_vec();
    short.pop();
    let mut long = frame.bytes().to_vec();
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
        worth_store_physical_format::RecordArtifactFile::Segment {
            segment: 99,
            generation: 1,
        },
        0,
        frame.bytes().len() as u32,
    )
    .expect("foreign segment coordinate");
    assert_eq!(
        PersistedPhysicalRecoveryFrame::new(
            target.persisted_subject(),
            wrong_segment,
            frame.bytes()
        ),
        None
    );
    assert_eq!(
        PersistedPhysicalRecoveryFrame::shared(
            target.persisted_subject(),
            wrong_segment,
            frame.shared_bytes()
        ),
        None
    );
}
