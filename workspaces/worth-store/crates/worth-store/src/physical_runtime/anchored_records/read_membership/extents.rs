//! A verified anchored payload can commit to a larger logical value using
//! the ordered tail of its own member table.

use super::{AnchoredRecordReadMembership, Failure};
use crate::physical_runtime::AnchoredRecordDamage;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"WSAPEXT1";
pub const ANCHORED_RECORD_EXTENT_BYTES: usize = 4 << 20;
const DESCRIPTOR_BYTES: usize = MAGIC.len() + 8 + 8 + 32;

/// Physical descriptor for the table suffix carrying one logical payload.
pub fn encode_anchored_extent_descriptor(
    length: u64,
    first_member: usize,
    digest: [u8; 32],
) -> [u8; DESCRIPTOR_BYTES] {
    let mut bytes = [0; DESCRIPTOR_BYTES];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..16].copy_from_slice(&length.to_le_bytes());
    bytes[16..24].copy_from_slice(&(first_member as u64).to_le_bytes());
    bytes[24..].copy_from_slice(&digest);
    bytes
}

impl AnchoredRecordReadMembership {
    /// Descriptive length and digest for consumers validating logical bytes.
    /// The physical version still identifies the anchored record itself.
    pub fn payload_commitment(&self) -> (u64, [u8; 32]) {
        self.extent_commitment.unwrap_or_else(|| {
            let version = self.membership().version();
            (version.payload_bytes(), version.payload_sha256())
        })
    }

    /// Bind a logical payload commitment to this original protected read.
    /// The bytes must match its existing physical payload commitment exactly.
    pub fn admit_extent_descriptor(
        &self,
        bytes: &[u8],
        maximum_payload_bytes: u64,
    ) -> Result<Option<(Self, usize)>, Failure> {
        if !bytes.starts_with(MAGIC) {
            return Ok(None);
        }
        let malformed = || Failure::Damaged(AnchoredRecordDamage::MalformedMemberTable);
        let version = self.membership().version();
        if bytes.len() != DESCRIPTOR_BYTES
            || version.payload_bytes() != DESCRIPTOR_BYTES as u64
            || <[u8; 32]>::from(Sha256::digest(bytes)) != version.payload_sha256()
        {
            return Err(Failure::Damaged(
                AnchoredRecordDamage::PayloadDigestMismatch,
            ));
        }
        let length = u64::from_le_bytes(bytes[8..16].try_into().expect("fixed"));
        if length > maximum_payload_bytes {
            return Err(Failure::LimitExceeded {
                payload_bytes: length,
            });
        }
        let first = usize::try_from(u64::from_le_bytes(bytes[16..24].try_into().expect("fixed")))
            .map_err(|_| malformed())?;
        let tail = self
            .membership()
            .members()
            .get(first..)
            .ok_or_else(malformed)?;
        let extent_bytes = ANCHORED_RECORD_EXTENT_BYTES as u64;
        if length == 0 || length.div_ceil(extent_bytes) != tail.len() as u64 {
            return Err(malformed());
        }
        for (index, member) in tail.iter().enumerate() {
            let expected = (length - index as u64 * extent_bytes).min(extent_bytes);
            if member.length() != expected {
                return Err(malformed());
            }
        }
        let digest = bytes[24..].try_into().expect("fixed");
        let mut bound = self.clone();
        bound.extent_commitment = Some((length, digest));
        Ok(Some((bound, first)))
    }
}
