use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use worth_store_physical_format::wal_frame::WAL_FRAME_V1_HEADER_BYTES;

#[test]
fn member_payload_does_not_survive_failure_or_unwind() {
    let mut scratch = WalFrameScratch::default();
    assert_eq!(scratch.payload.capacity(), INITIAL_CAPACITY);
    let mut group = scratch.group();
    let refused: Result<(), ()> = group.encode_member(|mut assembly| {
        assembly.payload_writer().extend_from_slice(b"refused");
        Err(())
    });
    assert_eq!(refused, Err(()));
    assert!(group.scratch.payload.is_empty());
    assert_eq!(group.scratch.payload.capacity(), INITIAL_CAPACITY);

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        group.encode_member::<()>(|mut assembly| {
            let bytes = assembly.payload_writer();
            assert_eq!(bytes.len(), WAL_FRAME_V1_HEADER_BYTES);
            bytes.resize(RETAIN_CEILING + 1, 7);
            panic!("interrupted member encoding");
        });
    }));
    assert!(unwound.is_err());
    assert!(group.scratch.payload.is_empty());
    assert_eq!(group.scratch.payload.capacity(), 0);
    group.encode_member(|mut assembly| {
        let bytes = assembly.payload_writer();
        assert_eq!(bytes.len(), WAL_FRAME_V1_HEADER_BYTES);
        assert_eq!(bytes.capacity(), INITIAL_CAPACITY);
    });
}

#[test]
fn conflicting_anchor_names_are_local_to_one_reservation() {
    let mut scratch = WalFrameScratch::default();
    let name = |s| RecordAnchorName::new(s).unwrap();
    let first = name("longanchorpartone.aaaaaaaaaaaaaa");
    let last = name("longanchorpartone.aaaaaaaaaaaaab");
    let mut group = scratch.group();
    assert!(group.claim(first));
    assert!(group.claim(last));
    for other in ["b", "c", "d", "e", "f", "g", "h"] {
        assert!(group.claim(name(other)));
    }
    assert!(!group.claim(first));
    assert!(!group.claim(last));
    assert!(!group.claim(name("h")));
    drop(group);
    assert!(scratch.group().claim(first));
}

#[test]
fn inline_claim_scan_matches_the_checked_vectors() {
    let key = |first, last| AnchorClaimKey { first, last };
    let claims = [key(1, 2), key(1, 3)];
    assert!(contains(&claims, key(1, 2)));
    assert!(contains(&claims, key(1, 3)));
    assert!(!contains(&claims, key(2, 3)));
    assert!(!contains(&claims[..1], key(1, 3)));
}
