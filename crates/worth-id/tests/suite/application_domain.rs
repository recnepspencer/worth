//! `Domain::Application` and `Derivation::application`: a downstream
//! application's digests are separated from one another by their framed
//! label, and from every kernel domain by the application domain's label.

use proptest::prelude::*;
use worth_id::{derive, Derivation, Domain};

use crate::sha256;

const RECEIPT: &str = "worth.analysis.receipt.v1";

fn application(label: &str, payload: &[u8]) -> [u8; 32] {
    Derivation::application(label).framed(payload).finish()
}

#[test]
fn application_digest_follows_the_pinned_byte_grammar() {
    let payload = b"payload";
    let expected = sha256(&[
        b"worth.application.v1\0",
        &25u64.to_le_bytes(),
        RECEIPT.as_bytes(),
        &7u64.to_le_bytes(),
        payload,
    ]);
    let digest = application(RECEIPT, payload);
    assert_eq!(digest, expected);
    // Computed by an independent SHA-256 (Python `hashlib`) over the same
    // bytes: a changed label, framing or field order moves every persisted
    // application digest, so the value is pinned.
    let pinned: [u8; 32] = [
        0x52, 0x8f, 0xd8, 0x3d, 0xef, 0x87, 0x00, 0x78, 0xd9, 0xc1, 0x8e, 0xc2, 0x29, 0x40, 0x6e,
        0x0f, 0xe3, 0xdd, 0x55, 0x6b, 0x52, 0xf9, 0xf2, 0x45, 0x0c, 0x58, 0x08, 0x46, 0x74, 0x8c,
        0x08, 0x1f,
    ];
    assert_eq!(digest, pinned);
}

#[test]
fn label_and_payload_boundary_cannot_shift() {
    assert_ne!(application("a", b"bc"), application("ab", b"c"));
    assert_ne!(application("", b"abc"), application("abc", b""));
    assert_ne!(
        Derivation::application("a").fixed(b"bc").finish(),
        Derivation::application("ab").fixed(b"c").finish(),
    );
}

#[test]
fn application_never_collides_with_a_kernel_domain() {
    let payload = b"receipt body";
    let digest = application(RECEIPT, payload);
    assert_ne!(
        digest,
        derive(Domain::Record, &[RECEIPT.as_bytes(), payload])
    );
    assert_ne!(digest, derive(Domain::Name, &[RECEIPT.as_bytes(), payload]));
    for domain in Domain::ALL.iter().filter(|d| **d != Domain::Application) {
        assert_ne!(
            digest,
            derive(*domain, &[RECEIPT.as_bytes(), payload]),
            "{domain:?}"
        );
        assert_ne!(
            Derivation::application(RECEIPT).finish(),
            Derivation::new(*domain).framed(RECEIPT.as_bytes()).finish(),
            "{domain:?}"
        );
    }
}

#[test]
fn application_is_the_framed_label_in_its_domain() {
    let payload = b"receipt body";
    assert_eq!(
        application(RECEIPT, payload),
        derive(Domain::Application, &[RECEIPT.as_bytes(), payload])
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn distinct_labels_never_share_a_digest(left: String, right: String, payload: Vec<u8>) {
        prop_assert_eq!(
            application(&left, &payload) == application(&right, &payload),
            left == right
        );
    }

    #[test]
    fn label_bytes_never_shift_into_the_payload(joined: String, payload: Vec<u8>, cut: usize) {
        let boundaries: Vec<usize> = (0..=joined.len())
            .filter(|index| joined.is_char_boundary(*index))
            .collect();
        let cut = boundaries[cut % boundaries.len()];
        let (label, spill) = joined.split_at(cut);
        let shifted = [spill.as_bytes(), payload.as_slice()].concat();
        prop_assert_eq!(
            application(label, &shifted) == application(&joined, &payload),
            cut == joined.len()
        );
    }
}
