use worth_foundational::Sha256Digest;
use worth_foundational_identities::facade::CanonicalDigestId;

pub(super) fn digest_hash_parts(parts: &[String]) -> String {
    let mut hasher = Sha256Digest::default();
    if parts.iter().any(|part| part.as_bytes().contains(&0x1f)) {
        // A framed extension ends in NUL. A nonempty legacy stream always
        // ends in the separator, so the two encodings have disjoint domains.
        hasher.update(b"worth.query.digest-parts.v2\0");
        for part in parts {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        hasher.update(&[0]);
    } else {
        // Preserve the existing byte identity of separator-free v1 records.
        for part in parts {
            hasher.update(part.as_bytes());
            hasher.update(&[0x1f]);
        }
    }
    CanonicalDigestId::new(hasher.finish()).render_hex()
}

pub fn hash_parts(parts: &[String]) -> String {
    digest_hash_parts(parts)
}

#[cfg(test)]
mod tests {
    use super::hash_parts;

    #[test]
    fn embedded_separator_cannot_create_another_part() {
        let separate = hash_parts(&["a".into(), "b".into()]);
        assert_eq!(
            separate,
            "023b8059a924f728a2155e4cc8b907389b6468b5ffba4905e3588ebe872d62d2"
        );
        assert_ne!(hash_parts(&["a\x1fb".into()]), separate);
        assert_ne!(
            hash_parts(&["a\x1fb".into(), "c".into()]),
            hash_parts(&["a".into(), "b\x1fc".into()]),
        );
    }
}
