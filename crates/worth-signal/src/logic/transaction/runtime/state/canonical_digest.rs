use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use worth_foundational_identities::facade::CanonicalDigestId;

/// Lowercase hexadecimal SHA-256 of `value`'s canonical JSON bytes.
///
/// The JSON is streamed into the hash, so the only allocation is the
/// 64-character result.
pub fn canonical_digest<T: Serialize>(value: &T) -> String {
    let mut writer = CanonicalDigestWriter(Sha256::new());
    serde_json::to_writer(&mut writer, value).expect("canonical proof serialization");
    CanonicalDigestId::new(writer.0.finalize().into()).render_hex()
}

struct CanonicalDigestWriter(Sha256);

impl Write for CanonicalDigestWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "canonical_digest_tests.rs"]
mod canonical_digest_tests;
