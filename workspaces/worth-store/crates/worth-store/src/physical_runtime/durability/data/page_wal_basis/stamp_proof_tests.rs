//! Stamping a frame with its WAL basis carries the basis a decode of the
//! stamped bytes would find, so the stamped frame is never decoded again;
//! untrusted bytes are still verified by the stamp and refused.
use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    certification_crc32c_invocations, decode_data_frame_page_lsn, encode_data_frame_page_lsn,
    DurableFrameKind, PhysicalPageLsn,
};

use super::causal_extension_tests::{delta, encoded_target, materialized_prior};
use super::{PageWalBasis, PageWalStampDenial};

#[test]
fn stamp_carries_the_basis_a_decode_of_the_stamped_frame_would_find() {
    let (target, prior) = materialized_prior(10);
    for entries in [
        &[(0, 11)][..],
        &[(0, 11), (1, 12)][..],
        &[(3, 40), (7, 99)][..],
    ] {
        let submitted = encoded_target(target, 10);
        let mut stamped = submitted.clone();
        let basis = PageWalBasis::stamp_frame(target, prior, delta(entries), &mut stamped)
            .expect("a strict causal extension is stamped");
        let mut separately_encoded = submitted;
        encode_data_frame_page_lsn(
            &mut separately_encoded,
            DurableFrameKind::InlinePage,
            basis.resulting_page_lsn(),
        )
        .expect("the codec stamps the same frame");
        assert_eq!(
            stamped, separately_encoded,
            "stamped bytes are bit-identical"
        );
        assert_eq!(
            decode_data_frame_page_lsn(&stamped, DurableFrameKind::InlinePage),
            Ok(basis.resulting_page_lsn()),
            "the carried pageLSN is the decoded pageLSN"
        );
        let last = entries.last().expect("nonempty entries").1;
        assert_eq!(basis.resulting_page_lsn(), PhysicalPageLsn::new(last));
        assert_eq!(
            basis.resulting_payload_digest(),
            <[u8; 32]>::from(Sha256::digest(&stamped)),
            "the carried digest is the digest of the stamped bytes"
        );
    }
}

#[test]
fn stamp_runs_no_checksum_beyond_the_codec_stamp_itself() {
    let (target, prior) = materialized_prior(10);
    let submitted = encoded_target(target, 10);
    let lsn = PhysicalPageLsn::new(12);

    let mut codec_only = submitted.clone();
    let before = certification_crc32c_invocations();
    encode_data_frame_page_lsn(&mut codec_only, DurableFrameKind::InlinePage, lsn).unwrap();
    let codec_stamp = certification_crc32c_invocations() - before;

    let before = certification_crc32c_invocations();
    decode_data_frame_page_lsn(&codec_only, DurableFrameKind::InlinePage).unwrap();
    let redecode = certification_crc32c_invocations() - before;

    let mut stamped = submitted;
    let before = certification_crc32c_invocations();
    PageWalBasis::stamp_frame(target, prior, delta(&[(0, 11), (1, 12)]), &mut stamped).unwrap();
    let basis_stamp = certification_crc32c_invocations() - before;

    assert!(redecode > 0, "a decode verifies the whole frame");
    assert_eq!(
        basis_stamp, codec_stamp,
        "the basis adds no checksum pass to the stamp"
    );
}

#[test]
fn stamp_refuses_untrusted_frames_and_leaves_their_bytes_unchanged() {
    let (target, prior) = materialized_prior(10);
    let submitted = encoded_target(target, 10);
    let mut corrupted_payload = submitted.clone();
    let middle = corrupted_payload.len() / 2;
    corrupted_payload[middle] ^= 0x40;
    let mut corrupted_checksum = submitted.clone();
    corrupted_checksum[44] ^= 0x01;
    let truncated = submitted[..submitted.len() - 1].to_vec();
    let mut wrong_kind = submitted;
    wrong_kind[8] = DurableFrameKind::Extent as u8;

    for untrusted in [corrupted_payload, corrupted_checksum, truncated, wrong_kind] {
        let mut bytes = untrusted.clone();
        assert_eq!(
            PageWalBasis::stamp_frame(target, prior, delta(&[(0, 11)]), &mut bytes),
            Err(PageWalStampDenial::InvalidFrame)
        );
        assert_eq!(bytes, untrusted, "a refused stamp writes nothing");
    }
}
