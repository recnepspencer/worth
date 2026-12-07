use sha2::{Digest, Sha256};
use worth_store_physical_format::wal_frame::{
    encode_admitted_wal_frame_v1, encode_wal_frame_v1, WalFrameV1EncodeRequest,
};

use super::ArtifactWritePayload;

fn request(payload: &[u8]) -> WalFrameV1EncodeRequest<'_> {
    WalFrameV1EncodeRequest::new(3, 1, 40, 42, b"member", payload).unwrap()
}

#[test]
fn raw_bytes_are_hashed_after_the_effect() {
    let bytes = b"raw record artifact bytes";
    let payload = ArtifactWritePayload::raw(bytes);
    assert_eq!(payload.bytes(), bytes);
    assert_eq!(
        payload.receipt_digest(),
        <[u8; 32]>::from(Sha256::digest(bytes))
    );
}

#[test]
fn a_sealed_frame_reports_its_sealed_header_identity_without_hashing_the_frame() {
    for length in [1, 7, 4_096, 16_384 + 3] {
        let redo = vec![0xa5; length];
        let frame = encode_admitted_wal_frame_v1(request(&redo));
        let sealed = ArtifactWritePayload::sealed_wal_frame(&frame);
        let raw = ArtifactWritePayload::raw(frame.bytes());
        assert_eq!(sealed.bytes(), raw.bytes());
        assert_eq!(sealed.bytes().as_ptr(), frame.bytes().as_ptr());
        assert_eq!(sealed.receipt_digest(), frame.frame_digest());
        assert_eq!(sealed.receipt_digest(), frame.header().frame_digest());
        assert_eq!(
            sealed.receipt_digest(),
            <[u8; 32]>::from(Sha256::digest(&frame.bytes()[..88]))
        );
    }
}

#[test]
fn frame_shaped_raw_bytes_are_still_hashed() {
    let frame = encode_admitted_wal_frame_v1(request(b"redo"));
    // The same frame bytes encoded without the shared handle, and a forged
    // copy whose last byte differs, both arrive as raw bytes: each receipt
    // hashes what it carries and never borrows the sealed frame's identity.
    let unsealed = encode_wal_frame_v1(request(b"redo"));
    assert_eq!(unsealed, frame.bytes());
    assert_eq!(
        ArtifactWritePayload::raw(&unsealed).receipt_digest(),
        <[u8; 32]>::from(Sha256::digest(&unsealed))
    );
    assert_ne!(
        ArtifactWritePayload::raw(&unsealed).receipt_digest(),
        frame.frame_digest()
    );
    let mut forged = unsealed;
    *forged.last_mut().unwrap() ^= 1;
    let forged_receipt = ArtifactWritePayload::raw(&forged).receipt_digest();
    assert_ne!(forged_receipt, frame.frame_digest());
    assert_eq!(forged_receipt, <[u8; 32]>::from(Sha256::digest(&forged)));
}
