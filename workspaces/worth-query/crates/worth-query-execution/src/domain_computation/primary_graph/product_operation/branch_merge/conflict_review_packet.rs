//! Canonical, tamper-evident packet for an unresolved conflicted merge preview.
//!
//! Strictly distinct from [`super::WorthQueryReviewPacket`] and
//! [`super::WorthQueryReviewDigest`] by both Rust type and hash domain tag:
//! unresolved conflicts can be inspected and verified against tampering, never
//! approved to settle a merge.
use std::fmt;

use worth_foundational::Sha256Digest;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::change::WorthQuerySemanticChange;
use super::conflict::WorthQueryMergeConflict;
use super::outcome::WorthQueryMergePreview;
use super::review::WorthQueryMergeReview;

mod encode;
#[cfg(test)]
mod tests;

/// The conflict review packet's encoding version.
pub const WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION: u16 = 1;

/// Stable wire identifier naming this canonical conflict review packet format.
pub const WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION_TAG: &str = "worth.conflict-review-packet/v1";

/// Domain separator distinct from `worth.review-packet` so a conflict packet
/// digest can never collide with an approvable clean review packet.
pub(self) const CONFLICT_PACKET_DOMAIN: &[u8] = b"worth.conflict-review-packet";

/// SHA-256 digest of one canonical conflict review packet.
///
/// Distinct from [`super::WorthQueryReviewDigest`] so an unresolved conflict
/// digest can never be submitted as an approval digest.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorthQueryConflictReviewDigest([u8; 32]);

impl WorthQueryConflictReviewDigest {
    pub const fn bytes(&self) -> [u8; 32] {
        self.0
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl fmt::Display for WorthQueryConflictReviewDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Canonical, tamper-evident packet binding an unresolved merge preview's
/// reviewed heads, merge bases, proposed changes, and structured conflicts.
#[derive(Clone, Debug)]
pub struct WorthQueryConflictReviewPacket {
    review: WorthQueryMergeReview,
    bases: Vec<CompositeCommitIdentity>,
    changes: Vec<WorthQuerySemanticChange>,
    conflicts: Vec<WorthQueryMergeConflict>,
    digest: WorthQueryConflictReviewDigest,
}

impl WorthQueryConflictReviewPacket {
    /// Seals a conflict review packet for an unresolved whole-product preview.
    ///
    /// Returns `None` when `preview` is scope-filtered, has no conflicts, or
    /// carries no bound [`WorthQueryMergeReview`] handle.
    pub fn seal(preview: &WorthQueryMergePreview) -> Option<Self> {
        if preview.scope_filtered() || preview.conflicts().is_empty() {
            return None;
        }
        let review = *preview.review()?;
        let mut bases = preview.bases().to_vec();
        bases.sort_unstable_by_key(CompositeCommitIdentity::ordinal);
        let changes = preview.changes().to_vec();
        let conflicts = preview.conflicts().to_vec();
        let digest = hash_canonical(&encode::encode_packet(
            &review, &bases, &changes, &conflicts,
        ));
        Some(Self {
            review,
            bases,
            changes,
            conflicts,
            digest,
        })
    }

    pub const fn schema_version(&self) -> u16 {
        WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION
    }

    pub const fn version_tag(&self) -> &'static str {
        WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION_TAG
    }

    pub const fn review(&self) -> WorthQueryMergeReview {
        self.review
    }

    pub fn merge_bases(&self) -> &[CompositeCommitIdentity] {
        &self.bases
    }

    pub fn changes(&self) -> &[WorthQuerySemanticChange] {
        &self.changes
    }

    pub fn conflicts(&self) -> &[WorthQueryMergeConflict] {
        &self.conflicts
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        encode::encode_packet(&self.review, &self.bases, &self.changes, &self.conflicts)
    }

    pub const fn digest(&self) -> WorthQueryConflictReviewDigest {
        self.digest
    }
}

impl WorthQueryMergePreview {
    /// Seals a canonical, tamper-evident conflict review packet when this
    /// whole-product preview carries unresolved conflicts and a bound review.
    pub fn conflict_review_packet(&self) -> Option<WorthQueryConflictReviewPacket> {
        WorthQueryConflictReviewPacket::seal(self)
    }
}

fn hash_canonical(canonical: &[u8]) -> WorthQueryConflictReviewDigest {
    let mut hashed = Sha256Digest::default();
    hashed.update(canonical);
    WorthQueryConflictReviewDigest(hashed.finish())
}
