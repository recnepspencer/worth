use sha2::{Digest, Sha256};
use worth_foundational_identities::facade::CanonicalDigestId;

pub fn digest_hash_parts(parts: &[String]) -> String {
    canonical_hash_parts(parts).render_hex()
}

pub fn canonical_hash_parts(parts: &[String]) -> CanonicalDigestId {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    CanonicalDigestId::new(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::canonical_hash_parts;

    #[test]
    fn digest_frames_part_boundaries() {
        assert_ne!(
            canonical_hash_parts(&["a\x1fb".to_owned()]),
            canonical_hash_parts(&["a".to_owned(), "b".to_owned()]),
        );
    }
}
