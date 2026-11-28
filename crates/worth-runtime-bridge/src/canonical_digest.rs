use sha2::{Digest, Sha256};

pub(crate) struct CanonicalDigest(sha2::digest::Output<Sha256>);

/// Hashes the exact canonical basis bytes once, even when used under multiple domain tags.
pub(crate) fn canonical_digest(basis: &str) -> CanonicalDigest {
    CanonicalDigest(Sha256::digest(basis.as_bytes()))
}

impl CanonicalDigest {
    pub(crate) fn finish(hasher: Sha256) -> Self {
        Self(hasher.finalize())
    }

    pub(crate) fn for_domain(&self, domain: &str) -> String {
        let digest = &self.0;
        format!("{domain}:sha256:{digest:x}")
    }
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0xf)]));
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::{canonical_digest, hex_bytes};

    #[test]
    fn canonical_digest_preserves_domain_and_lowercase_octets() {
        let digest = canonical_digest("abc");
        assert_eq!(
            digest.for_domain("bridge-test"),
            "bridge-test:sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hex_bytes(&[0, 1, 0x0f, 0xab, 0xff]), "00010fabff");
    }
}
