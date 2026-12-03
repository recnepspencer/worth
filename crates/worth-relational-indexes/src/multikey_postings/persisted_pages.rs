//! Persisted sealed index pages across cold reopen under Arch Law 18
//! (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PersistedPages.lean`).
//!
//! Every persisted index root carries a cryptographic SHA-256 commitment and an
//! authority stamp `(basis_version, branch_incarnation, domain_identity, domain_version)`.
//! On corruption, domain/incarnation mismatch, or `stamp.basis_version > data_basis`,
//! reopen discards the derived pages and returns `Rebuilding` (Arch Law 18).
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::bm25_topk::Bm25BlockSummary;
use super::posting_index::{MultikeyPostingIndex, PostingBlock, RowDocMeta};

/// Authority & domain version stamp carried by every persisted derived index root.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedMultikeyIndexStamp {
    pub basis_version: u64,
    pub branch_incarnation: u64,
    pub domain_identity: String,
    pub domain_version: u32,
}

/// One sealed persisted posting page for a single key block.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedPostingPage<K, R> {
    pub key: K,
    pub block_ordinal: u32,
    pub summary: Bm25BlockSummary,
    pub payload: Vec<u8>,
    pub sha256: [u8; 32],
    #[serde(skip)]
    _marker: std::marker::PhantomData<R>,
}

/// Persisted sealed root manifest + sealed posting pages + doc metadata.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedMultikeyIndexRoot<K, R> {
    pub stamp: PersistedMultikeyIndexStamp,
    pub page_digests: Vec<[u8; 32]>,
    pub docs_payload: Vec<u8>,
    pub docs_sha256: [u8; 32],
    pub root_digest: [u8; 32],
    pub pages: Vec<PersistedPostingPage<K, R>>,
}

/// Authoritative reopen context established from the durable data root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorityReopenContext {
    pub expected_incarnation: u64,
    pub expected_domain_identity: String,
    pub expected_domain_version: u32,
    pub authoritative_data_basis: u64,
}

/// One authoritative WAL row delta entry (`before_row` -> `after_row`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WalRowDelta<K, R> {
    pub basis_version: u64,
    pub row_id: R,
    pub before_postings: Option<Vec<(K, u64)>>,
    pub after_postings: Option<(Vec<(K, u64)>, u64)>,
}

/// Cold-reopen outcome under Arch Law 18: either validated + caught-up `Ready`,
/// or `Rebuilding` when the derived index is discarded due to corruption,
/// stamp mismatch, or being ahead of authoritative data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PersistedIndexReopenOutcome<K: Ord, R: Copy + Ord> {
    Ready(MultikeyPostingIndex<K, R>),
    Rebuilding,
}

/// Seals a `MultikeyPostingIndex` into content-addressed posting pages and a
/// stamped root commitment (`PersistedPages.lean: writeSealedPages` + `publishIndexRoot`).
pub fn seal_persisted_pages<K, R>(
    index: &MultikeyPostingIndex<K, R>,
    stamp: PersistedMultikeyIndexStamp,
) -> Result<PersistedMultikeyIndexRoot<K, R>, String>
where
    K: Ord + Clone + Serialize,
    R: Copy + Ord + Serialize,
{
    let mut pages = Vec::new();
    let mut page_digests = Vec::new();
    for (key, blocks) in index.key_blocks() {
        for (ordinal, block) in blocks.iter().enumerate() {
            let payload =
                rmp_serde::to_vec(block).map_err(|e| format!("encode posting page: {e}"))?;
            let digest: [u8; 32] = Sha256::digest(&payload).into();
            page_digests.push(digest);
            pages.push(PersistedPostingPage {
                key: key.clone(),
                block_ordinal: ordinal as u32,
                summary: block.summary,
                payload,
                sha256: digest,
                _marker: std::marker::PhantomData,
            });
        }
    }
    let docs_vec: Vec<(R, RowDocMeta)> = index.docs().iter().map(|(&r, &m)| (r, m)).collect();
    let docs_payload =
        rmp_serde::to_vec(&docs_vec).map_err(|e| format!("encode docs metadata: {e}"))?;
    let docs_sha256: [u8; 32] = Sha256::digest(&docs_payload).into();
    let root_digest = compute_root_digest(&stamp, &page_digests, docs_sha256)?;
    Ok(PersistedMultikeyIndexRoot {
        stamp,
        page_digests,
        docs_payload,
        docs_sha256,
        root_digest,
        pages,
    })
}

/// Validates root stamp & commitment in O(1), verifies sealed pages, and
/// replays only unapplied WAL row deltas (`basis_version > stamp.basis_version`).
/// Returns `Rebuilding` on any integrity/stamp/ahead-of-authority violation (Arch Law 18).
pub fn reopen_persisted_pages<K, R>(
    ctx: &AuthorityReopenContext,
    persisted: Option<&PersistedMultikeyIndexRoot<K, R>>,
    wal_deltas: &[WalRowDelta<K, R>],
) -> PersistedIndexReopenOutcome<K, R>
where
    K: Ord + Clone + Serialize + for<'de> Deserialize<'de>,
    R: Copy + Ord + Serialize + for<'de> Deserialize<'de>,
{
    let Some(root) = persisted else {
        return PersistedIndexReopenOutcome::Rebuilding;
    };
    if !validate_root_stamp_and_commitment(ctx, root) {
        return PersistedIndexReopenOutcome::Rebuilding;
    }
    let docs_actual: [u8; 32] = Sha256::digest(&root.docs_payload).into();
    if docs_actual != root.docs_sha256 {
        return PersistedIndexReopenOutcome::Rebuilding;
    }
    let Ok(docs_vec) = rmp_serde::from_slice::<Vec<(R, RowDocMeta)>>(&root.docs_payload) else {
        return PersistedIndexReopenOutcome::Rebuilding;
    };
    if root.pages.len() != root.page_digests.len() {
        return PersistedIndexReopenOutcome::Rebuilding;
    }

    let mut index = MultikeyPostingIndex::<K, R>::new();
    for (row_id, meta) in docs_vec {
        index.total_doc_len = index.total_doc_len.saturating_add(u128::from(meta.doc_len));
        index.docs.insert(row_id, meta);
    }
    for (page, expected_digest) in root.pages.iter().zip(&root.page_digests) {
        let actual: [u8; 32] = Sha256::digest(&page.payload).into();
        if actual != page.sha256 || actual != *expected_digest {
            return PersistedIndexReopenOutcome::Rebuilding;
        }
        let Ok(block) = rmp_serde::from_slice::<PostingBlock<R>>(&page.payload) else {
            return PersistedIndexReopenOutcome::Rebuilding;
        };
        if block.summary != page.summary {
            return PersistedIndexReopenOutcome::Rebuilding;
        }
        index.postings.entry(page.key.clone()).or_default().push(block);
    }

    // Apply only uncovered WAL deltas strictly after `root.stamp.basis_version`
    // and up to `ctx.authoritative_data_basis` (idempotent over untruncated prefixes).
    for delta in wal_deltas {
        if delta.basis_version <= root.stamp.basis_version
            || delta.basis_version > ctx.authoritative_data_basis
        {
            continue;
        }
        let after = delta
            .after_postings
            .as_ref()
            .map(|(entries, len)| (entries.as_slice(), *len));
        index.apply_row_delta(delta.row_id, delta.before_postings.as_deref(), after);
    }
    PersistedIndexReopenOutcome::Ready(index)
}

/// O(1) root stamp & SHA-256 root commitment check (`PersistedPages.lean: validateRootStampAndCommit`).
pub fn validate_root_stamp_and_commitment<K, R>(
    ctx: &AuthorityReopenContext,
    root: &PersistedMultikeyIndexRoot<K, R>,
) -> bool {
    if root.stamp.branch_incarnation != ctx.expected_incarnation
        || root.stamp.domain_identity != ctx.expected_domain_identity
        || root.stamp.domain_version != ctx.expected_domain_version
        || root.stamp.basis_version > ctx.authoritative_data_basis
    {
        return false;
    }
    let Ok(expected) = compute_root_digest(&root.stamp, &root.page_digests, root.docs_sha256) else {
        return false;
    };
    expected == root.root_digest
}

fn compute_root_digest(
    stamp: &PersistedMultikeyIndexStamp,
    page_digests: &[[u8; 32]],
    docs_sha256: [u8; 32],
) -> Result<[u8; 32], String> {
    let bytes = rmp_serde::to_vec(&(stamp, page_digests, docs_sha256))
        .map_err(|e| format!("encode root commitment: {e}"))?;
    Ok(Sha256::digest(&bytes).into())
}
