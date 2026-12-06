use worth_foundational::Sha256Digest;
use worth_foundational_identities::facade::CanonicalDigestId;

use super::{HeadScope, WorthQueryExpectedHead};

const PREFIX: &str = "worth-head-v1.";
const HEX_LEN: usize = 64;

/// Why an opaque expected-head string could not be decoded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExpectedHeadDecodeError {
    /// The version, length, or encoding is unsupported.
    InvalidFormat,
    /// The contents do not match their checksum.
    ChecksumMismatch,
}

worth_query_admission::query_denial_report!(
    ExpectedHeadDecodeError, "query.expected_head.decode", "The expected-head token could not be decoded.",
    match {
        Self::InvalidFormat => (InvalidInput),
        Self::ChecksumMismatch => (InvalidInput),
    }
);

impl WorthQueryExpectedHead {
    /// Encodes a Directory token for transport or storage. Returns `None` for
    /// a Memory token, which is usable only in its originating live Home.
    pub fn to_opaque_string(self) -> Option<String> {
        let HeadScope::Directory(head) = self.0 else {
            return None;
        };
        Some(format!(
            "{PREFIX}{}.{}",
            head.render_hex(),
            checksum(head).render_hex()
        ))
    }

    /// Decodes a Directory token. A checksum detects alterations in transit.
    /// The resulting token is a caller-supplied precondition. The write still
    /// requires authorization and compares the token with the observed head.
    pub fn parse_opaque_string(wire: &str) -> Result<Self, ExpectedHeadDecodeError> {
        use ExpectedHeadDecodeError::{ChecksumMismatch, InvalidFormat};

        if wire.len() != PREFIX.len() + 2 * HEX_LEN + 1 {
            return Err(InvalidFormat);
        }
        let (head_text, checksum_text) = wire
            .strip_prefix(PREFIX)
            .and_then(|body| body.split_once('.'))
            .ok_or(InvalidFormat)?;
        let head = CanonicalDigestId::parse_hex(head_text).ok_or(InvalidFormat)?;
        let claimed_checksum = CanonicalDigestId::parse_hex(checksum_text).ok_or(InvalidFormat)?;
        if head_text.as_bytes() != head.render_hex_bytes()
            || checksum_text.as_bytes() != claimed_checksum.render_hex_bytes()
        {
            return Err(InvalidFormat);
        }
        if claimed_checksum != checksum(head) {
            return Err(ChecksumMismatch);
        }
        Ok(Self(HeadScope::Directory(head)))
    }
}

fn checksum(head: CanonicalDigestId) -> CanonicalDigestId {
    let mut digest = Sha256Digest::default();
    digest.update(b"worth.query.expected-head.wire.v1");
    digest.update(head.bytes());
    CanonicalDigestId::new(digest.finish())
}
