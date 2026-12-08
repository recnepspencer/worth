//! Shared proof of a recomputed retained window anchor.
use sha2::{Digest, Sha256};
use worth_relational::facade::identity::{EntityId, VersionId};

const RESUME_ANCHOR_PROOF_DOMAIN: &[u8] = b"worth.query.root_window.recomputed_anchor.v1";

/// Computes the opaque 256-bit cryptographic proof that a root window genuinely
/// recomputed its resume boundary from `root` on `snapshot_version` for
/// `request_binding_digest` under the caller's per-page `anchor_nonce`.
pub fn compute_resume_anchor_proof(
    anchor_nonce: &[u8; 32],
    root: EntityId,
    snapshot_version: VersionId,
    request_binding_digest: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(RESUME_ANCHOR_PROOF_DOMAIN);
    hasher.update(anchor_nonce);
    hasher.update(root.partition_id.0.to_le_bytes());
    hasher.update(root.local_slot.0.to_le_bytes());
    hasher.update(root.generation.0.to_le_bytes());
    hasher.update(snapshot_version.0.to_le_bytes());
    hasher.update(request_binding_digest);
    hasher.finalize().into()
}
