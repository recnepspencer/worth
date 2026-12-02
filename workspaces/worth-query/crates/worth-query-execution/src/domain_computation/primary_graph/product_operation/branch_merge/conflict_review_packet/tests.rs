use worth_query_declaration::facade::application_query::HistoryRefValue;

use super::super::conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryViolatedRule,
};
use super::super::review::WorthQueryMergeReview;
use super::super::review_packet::PACKET_DOMAIN;
use super::{
    encode::encode_packet, hash_canonical, CONFLICT_PACKET_DOMAIN,
    WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION,
};

fn sample_review(
    target_branch: u64,
    target_byte: u8,
    source_branch: u64,
    source_byte: u8,
) -> WorthQueryMergeReview {
    WorthQueryMergeReview::from_canonical_heads(
        target_branch,
        HistoryRefValue::from_opaque_bytes([target_byte; 32]),
        source_branch,
        HistoryRefValue::from_opaque_bytes([source_byte; 32]),
    )
}

fn sample_conflicts() -> Vec<WorthQueryMergeConflict> {
    vec![
        WorthQueryMergeConflict::new(
            WorthQueryConflictSubject::Capability {
                ability: "bank.ledger.branch".to_owned(),
            },
            WorthQueryConflictKind::CapabilityRequired,
        ),
        WorthQueryMergeConflict::new(
            WorthQueryConflictSubject::Invariant {
                rule: WorthQueryViolatedRule::Schema,
            },
            WorthQueryConflictKind::PostMergeInvariant,
        ),
    ]
}

#[test]
fn conflict_review_packet_encoding_uses_canonical_head_bytes_not_display() {
    let review = sample_review(0x0102_0304_0506_0708, 0xaa, 0x1112_1314_1516_1718, 0xbb);
    let conflicts = sample_conflicts();
    let encoded = encode_packet(&review, &[], &[], &conflicts);

    let mut expected_prefix = Vec::new();
    expected_prefix.extend_from_slice(&(CONFLICT_PACKET_DOMAIN.len() as u64).to_le_bytes());
    expected_prefix.extend_from_slice(CONFLICT_PACKET_DOMAIN);
    let version = WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION.to_le_bytes();
    expected_prefix.extend_from_slice(&(version.len() as u64).to_le_bytes());
    expected_prefix.extend_from_slice(&version);
    expected_prefix.extend_from_slice(&0x0102_0304_0506_0708_u64.to_le_bytes());
    expected_prefix.extend_from_slice(&32_u64.to_le_bytes());
    expected_prefix.extend_from_slice(&[0xaa; 32]);
    expected_prefix.extend_from_slice(&0x1112_1314_1516_1718_u64.to_le_bytes());
    expected_prefix.extend_from_slice(&32_u64.to_le_bytes());
    expected_prefix.extend_from_slice(&[0xbb; 32]);

    assert!(
        encoded.starts_with(&expected_prefix),
        "packet header must encode domain, version, and structured head bytes canonically"
    );
    let display = review.to_string();
    assert!(
        !encoded
            .windows(display.len())
            .any(|window| window == display.as_bytes()),
        "canonical packet bytes must not depend on Display formatting"
    );
    assert!(
        !encoded
            .windows(4)
            .any(|window| window == b"wm1." || window == b"wh1_"),
        "canonical packet bytes must not embed wire Display prefixes"
    );
    assert_ne!(CONFLICT_PACKET_DOMAIN, PACKET_DOMAIN);
}

#[test]
fn conflict_review_packet_digest_is_stable_order_independent_and_head_sensitive() {
    let review = sample_review(11, 0x10, 22, 0x20);
    let conflicts = sample_conflicts();
    let reversed: Vec<_> = conflicts.iter().rev().cloned().collect();

    let bytes_a = encode_packet(&review, &[], &[], &conflicts);
    let bytes_b = encode_packet(&review, &[], &[], &reversed);
    assert_eq!(
        bytes_a, bytes_b,
        "conflict ordering must canonicalize identically"
    );

    let digest = hash_canonical(&bytes_a);
    assert_eq!(digest, hash_canonical(&bytes_b));

    let changed_target_branch = hash_canonical(&encode_packet(
        &sample_review(12, 0x10, 22, 0x20),
        &[],
        &[],
        &conflicts,
    ));
    let changed_target_commit = hash_canonical(&encode_packet(
        &sample_review(11, 0x11, 22, 0x20),
        &[],
        &[],
        &conflicts,
    ));
    let changed_source_branch = hash_canonical(&encode_packet(
        &sample_review(11, 0x10, 23, 0x20),
        &[],
        &[],
        &conflicts,
    ));
    let changed_source_commit = hash_canonical(&encode_packet(
        &sample_review(11, 0x10, 22, 0x21),
        &[],
        &[],
        &conflicts,
    ));
    let swapped_sides = hash_canonical(&encode_packet(
        &sample_review(22, 0x20, 11, 0x10),
        &[],
        &[],
        &conflicts,
    ));

    for mutated in [
        changed_target_branch,
        changed_target_commit,
        changed_source_branch,
        changed_source_commit,
        swapped_sides,
    ] {
        assert_ne!(
            mutated, digest,
            "every head field must affect the canonical digest"
        );
    }
}
