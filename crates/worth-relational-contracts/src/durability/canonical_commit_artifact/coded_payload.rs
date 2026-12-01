//! Physical carriage of one logical v8 payload. A frame stores either the
//! logical MessagePack bytes themselves or a deduplicated coding of them.
//!
//! The header digest always commits to the LOGICAL payload leaves, so the
//! journal, manifests and checkpoints see one identity whichever carriage a
//! frame uses. A coded payload is `CODED_PAYLOAD_TAG`, a 32-byte seal, then
//! the back-reference operations. The seal binds the stored operations to the
//! header's position, commit and logical digest, so frame verification proves
//! physical integrity without expanding; readmission expands under the request
//! and recomputes the logical digest before any decode.

use super::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Refusal;
use super::payload_digest::RelationalCanonicalCommitArtifactDigest as Digest;
use sha2::{Digest as _, Sha256};

/// MessagePack never emits `0xc1`; a logical payload always opens with a map.
pub const CODED_PAYLOAD_TAG: u8 = 0xc1;
pub const SEAL_LEN: usize = 32;
/// Bytes a coded payload carries before its operations.
pub const CODED_PREFIX_LEN: usize = 1 + SEAL_LEN;
const SEAL_DOMAIN: &[u8] = b"worth.relational.canonical.coded.v13\0";

/// The two physical carriages of one logical payload.
#[derive(Clone, Copy)]
pub enum StoredCanonicalPayload<'a> {
    Logical(&'a [u8]),
    Coded {
        seal: &'a [u8; SEAL_LEN],
        operations: &'a [u8],
    },
}

impl<'a> StoredCanonicalPayload<'a> {
    pub fn classify(payload: &'a [u8]) -> Result<Self, Refusal> {
        if payload.first() != Some(&CODED_PAYLOAD_TAG) {
            return Ok(Self::Logical(payload));
        }
        let seal = payload
            .get(1..CODED_PREFIX_LEN)
            .and_then(|seal| <&[u8; SEAL_LEN]>::try_from(seal).ok())
            .ok_or(Refusal::InvalidPayloadShape)?;
        Ok(Self::Coded {
            seal,
            operations: &payload[CODED_PREFIX_LEN..],
        })
    }
}

/// The incremental seal of coded operations under one header.
pub struct CodedPayloadSeal(Sha256);

impl CodedPayloadSeal {
    pub fn new(position: u64, commit: u64, digest: &Digest) -> Self {
        let mut seal = Sha256::new();
        seal.update(SEAL_DOMAIN);
        seal.update(position.to_le_bytes());
        seal.update(commit.to_le_bytes());
        seal.update(digest.as_bytes());
        Self(seal)
    }
    pub fn update(&mut self, operations: &[u8]) {
        self.0.update(operations);
    }
    pub fn finish(self) -> [u8; SEAL_LEN] {
        self.0.finalize().into()
    }
}

/// The seal of contiguous coded `operations`. Work is charged per 4 KiB
/// chunk through `charge`, so a request-scoped caller stays funded.
pub fn coded_payload_seal<E>(
    position: u64,
    commit: u64,
    digest: &Digest,
    operations: &[u8],
    mut charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<[u8; SEAL_LEN], E> {
    let mut seal = CodedPayloadSeal::new(position, commit, digest);
    for chunk in operations.chunks(4096) {
        charge(chunk.len() as u64)?;
        seal.update(chunk);
    }
    Ok(seal.finish())
}

/// Require that `seal` binds `operations` to this header.
pub fn require_coded_seal<E>(
    position: u64,
    commit: u64,
    digest: &Digest,
    seal: &[u8; SEAL_LEN],
    operations: &[u8],
    charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<Result<(), Refusal>, E> {
    let computed = coded_payload_seal(position, commit, digest, operations, charge)?;
    Ok(if &computed == seal {
        Ok(())
    } else {
        Err(Refusal::SealMismatch)
    })
}
