//! M9: a digest finds candidates, and only the whole key decides.
use worth_merge_algebra::reconciler::{corresponding_key, KeyedCandidate};

fn candidate(digest: u8, key: &[u8]) -> KeyedCandidate {
    KeyedCandidate {
        digest: vec![digest],
        key: key.to_vec(),
    }
}

#[test]
fn keys_that_share_a_digest_are_still_two_keys() {
    let digest = vec![7];
    let bucket = vec![candidate(7, b"other"), candidate(7, b"same")];
    assert_eq!(
        corresponding_key(&digest, &b"same".to_vec(), &bucket),
        Some(1)
    );
    assert_eq!(corresponding_key(&digest, &b"sam".to_vec(), &bucket), None);
    assert_eq!(
        corresponding_key(&digest, &b"same!".to_vec(), &bucket),
        None
    );
    let elsewhere = vec![candidate(8, b"same")];
    assert_eq!(
        corresponding_key(&digest, &b"same".to_vec(), &elsewhere),
        None
    );
}
