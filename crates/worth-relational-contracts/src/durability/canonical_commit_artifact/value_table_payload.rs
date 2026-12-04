//! Physical seal for the v14 commit value table. The header commitment names
//! the logical commit. This seal binds the stored expansion length and tokens
//! to that commitment so integrity checks can use the stored bytes directly.

use super::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Refusal;
use super::payload_digest::RelationalCanonicalCommitArtifactDigest as Digest;
use sha2::{Digest as _, Sha256};

pub const SEAL_LEN: usize = 32;
pub const LENGTH_LEN: usize = size_of::<u64>();
pub const PREFIX_LEN: usize = SEAL_LEN + LENGTH_LEN;
const SEAL_DOMAIN: &[u8] = b"worth.relational.canonical.value-table.v14\0";

pub fn split(payload: &[u8]) -> Result<(&[u8; SEAL_LEN], &[u8]), Refusal> {
    payload
        .split_first_chunk()
        .ok_or(Refusal::InvalidPayloadShape)
}

/// The incremental seal of normalized payload bytes under one header.
pub struct NormalizedPayloadSeal(Sha256);

impl NormalizedPayloadSeal {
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

/// The seal of contiguous normalized payload bytes. Work is charged per 4 KiB
/// chunk through `charge`, so a request-scoped caller stays funded.
pub fn payload_seal<E>(
    position: u64,
    commit: u64,
    digest: &Digest,
    operations: &[u8],
    mut charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<[u8; SEAL_LEN], E> {
    let mut seal = NormalizedPayloadSeal::new(position, commit, digest);
    for chunk in operations.chunks(4096) {
        charge(chunk.len() as u64)?;
        seal.update(chunk);
    }
    Ok(seal.finish())
}

/// Require that `seal` binds `operations` to this header.
pub fn require_seal<E>(
    position: u64,
    commit: u64,
    digest: &Digest,
    seal: &[u8; SEAL_LEN],
    operations: &[u8],
    charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<Result<(), Refusal>, E> {
    let computed = payload_seal(position, commit, digest, operations, charge)?;
    Ok(if &computed == seal {
        Ok(())
    } else {
        Err(Refusal::SealMismatch)
    })
}
