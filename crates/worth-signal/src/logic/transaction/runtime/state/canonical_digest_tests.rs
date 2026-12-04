use super::canonical_digest;
use serde::Serialize;

#[derive(Serialize)]
struct EscapedBasis<'a> {
    a: &'a str,
    n: Vec<u8>,
}

#[test]
fn canonical_digest_matches_known_sha256_of_canonical_json() {
    // Independent oracle: SHA-256 of the literal JSON text, computed outside Rust.
    assert_eq!(
        canonical_digest(&Vec::<u64>::new()),
        "4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945"
    );
    assert_eq!(
        canonical_digest(&()),
        "74234e98afe7498fb5daf1f36ac2d78acc339464f950703b8c019892f982b90b"
    );
    assert_eq!(
        canonical_digest(&EscapedBasis {
            a: "quoted \"x\"",
            n: vec![1, 2],
        }),
        "3a9d982930de7101878d6840aa0d1e6ef8e1a657d24bf71e3ed18e985c6f06cf"
    );
}

#[test]
fn canonical_digest_renders_every_byte_as_two_lowercase_hex_digits() {
    for value in ["", "\u{0}", "\u{2603}\\newline\n", "é\u{0001}"] {
        let digest = canonical_digest(&value);
        assert_eq!(digest.len(), 64, "{value:?}");
        assert!(
            digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
            "{value:?} -> {digest}"
        );
    }
}
