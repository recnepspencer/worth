use sha2::{Digest, Sha256};

pub(crate) struct CanonicalDigest(sha2::digest::Output<Sha256>);

/// Hashes the exact canonical basis bytes once, even when used under multiple domain tags.
pub(crate) fn canonical_digest(basis: &str) -> CanonicalDigest {
    CanonicalDigest(Sha256::digest(basis.as_bytes()))
}

pub(crate) fn canonical_digest_parts(
    parts: impl IntoIterator<Item = impl AsRef<[u8]>>,
) -> CanonicalDigest {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(part.as_ref());
    }
    CanonicalDigest(digest.finalize())
}

pub(crate) fn try_write_canonical_digest<E>(
    write: impl FnOnce(&mut dyn FnMut(&[u8])) -> Result<(), E>,
) -> Result<CanonicalDigest, E> {
    let mut digest = Sha256::new();
    write(&mut |bytes| digest.update(bytes))?;
    Ok(CanonicalDigest(digest.finalize()))
}

impl CanonicalDigest {
    pub(crate) fn into_bytes(self) -> [u8; 32] {
        self.0.into()
    }

    /// `{domain}:sha256:{lowercase hex}`, written into one exactly sized buffer.
    pub(crate) fn for_domain(&self, domain: &str) -> String {
        const TAG: &str = ":sha256:";
        let mut labelled = String::with_capacity(domain.len() + TAG.len() + 2 * self.0.len());
        labelled.push_str(domain);
        labelled.push_str(TAG);
        push_hex(&mut labelled, &self.0);
        labelled
    }
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    push_hex(&mut encoded, bytes);
    encoded
}

fn push_hex(text: &mut String, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0xf)]));
    }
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
