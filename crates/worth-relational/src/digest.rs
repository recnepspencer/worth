//! Domain-separated digests. Every canonical SHA-256 the crate takes —
//! commit ids, minted slots, claim and run keys, receipts, page keys —
//! starts with its domain's NUL-terminated tag, so two kinds of digest
//! never collide by construction, whatever bytes follow the tag.

use sha2::{Digest, Sha256};

/// A SHA-256 already holding `domain`'s tag.
pub(crate) fn tagged(domain: &'static str) -> Sha256 {
    Sha256::new()
        .chain_update(domain.as_bytes())
        .chain_update([0])
}
