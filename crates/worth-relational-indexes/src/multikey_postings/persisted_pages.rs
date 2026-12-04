//! Persisted sealed index pages across cold reopen under Arch Law 18
//! (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PersistedPages.lean`).
//!
//! Every persisted index root carries a cryptographic SHA-256 commitment and an
//! authority stamp `(basis_version, branch_incarnation, domain_identity, domain_version)`.
//! On corruption, domain/incarnation mismatch, or `stamp.basis_version > data_basis`,
//! reopen discards the derived pages and returns `Rebuilding` (Arch Law 18).
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{ops::Bound, sync::Arc};

use super::bm25_topk::Bm25BlockSummary;
use super::posting_index::{
    summarize_entries, MultikeyPostingIndex, PostingBlock, RowDocMeta, POSTING_BLOCK_SIZE,
};
use super::posting_tree::PostingTree;

const MAX_PAGE_BYTES: usize = 64 * 1024;

/// Authority & domain version stamp carried by every persisted derived index root.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedMultikeyIndexStamp {
    pub basis_version: u64,
    pub branch_incarnation: u64,
    pub branch_lineage: [u8; 32],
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
    pub docs_pages: Vec<Vec<u8>>,
    pub docs_digests: Vec<[u8; 32]>,
    pub root_digest: [u8; 32],
    pub pages: Vec<PersistedPostingPage<K, R>>,
}

/// Authoritative reopen context established from the durable data root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorityReopenContext {
    pub expected_incarnation: u64,
    pub expected_lineage: [u8; 32],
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
#[derive(Debug, Eq, PartialEq)]
pub enum PersistedIndexReopenOutcome<K: Clone + Ord, R: Copy + Ord> {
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
    for (key, blocks) in index.key_blocks((Bound::Unbounded, Bound::Unbounded)) {
        for (ordinal, block) in blocks.enumerate() {
            let ordinal = u32::try_from(ordinal).map_err(|error| error.to_string())?;
            let payload = encode_page(&(key, ordinal, block))?;
            let digest = Sha256::digest(&payload).into();
            page_digests.push(digest);
            pages.push(PersistedPostingPage {
                key: key.clone(),
                block_ordinal: ordinal,
                summary: block.summary,
                payload,
                sha256: digest,
                _marker: std::marker::PhantomData,
            });
        }
    }
    let mut docs_pages = Vec::new();
    let mut docs_batch = Vec::with_capacity(POSTING_BLOCK_SIZE);
    for pair in index.docs() {
        docs_batch.push(pair);
        if docs_batch.len() == POSTING_BLOCK_SIZE {
            docs_pages.push(encode_page(&docs_batch)?);
            docs_batch.clear();
        }
    }
    if !docs_batch.is_empty() {
        docs_pages.push(encode_page(&docs_batch)?);
    }
    let docs_digests: Vec<_> = docs_pages
        .iter()
        .map(|page| Sha256::digest(page).into())
        .collect();
    let root_digest = compute_root_digest(&stamp, &page_digests, &docs_digests)?;
    Ok(PersistedMultikeyIndexRoot {
        stamp,
        page_digests,
        docs_pages,
        docs_digests,
        root_digest,
        pages,
    })
}

/// Validates the root stamp and commitment, verifies sealed pages, and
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
    let Some(mut index) = decode_index(root) else {
        return PersistedIndexReopenOutcome::Rebuilding;
    };

    let mut covered = root.stamp.basis_version;
    for delta in wal_deltas {
        if delta.basis_version <= root.stamp.basis_version {
            continue;
        }
        if delta.basis_version > ctx.authoritative_data_basis {
            break;
        }
        if delta.basis_version < covered || delta.basis_version - covered > 1 {
            return PersistedIndexReopenOutcome::Rebuilding;
        }
        covered = delta.basis_version;
        let after = delta
            .after_postings
            .as_ref()
            .map(|(entries, len)| (entries.as_slice(), *len));
        index.apply_row_delta(delta.row_id, delta.before_postings.as_deref(), after);
    }
    if covered != ctx.authoritative_data_basis {
        return PersistedIndexReopenOutcome::Rebuilding;
    }
    PersistedIndexReopenOutcome::Ready(index)
}

fn decode_index<K, R>(root: &PersistedMultikeyIndexRoot<K, R>) -> Option<MultikeyPostingIndex<K, R>>
where
    K: Clone + Ord + for<'de> Deserialize<'de>,
    R: Copy + Ord + for<'de> Deserialize<'de>,
{
    if root.pages.len() != root.page_digests.len()
        || root.docs_pages.len() != root.docs_digests.len()
    {
        return None;
    }
    let mut index = MultikeyPostingIndex::new();
    let mut previous = None;
    for (page, digest) in root.docs_pages.iter().zip(&root.docs_digests) {
        let rows: Vec<(R, RowDocMeta)> = decode_page(page, digest)?;
        if rows.is_empty() || rows.len() > POSTING_BLOCK_SIZE {
            return None;
        }
        for (row, meta) in rows {
            if previous.is_some_and(|last| last >= row) {
                return None;
            }
            previous = Some(row);
            index.total_doc_len += u128::from(meta.doc_len);
            index.docs.insert(row, meta);
        }
    }

    let mut pages = root.pages.iter().zip(&root.page_digests).peekable();
    while let Some((first, _)) = pages.peek() {
        let key = first.key.clone();
        if index
            .postings
            .get_max()
            .is_some_and(|(last, _)| *last >= key)
        {
            return None;
        }
        let mut blocks: Vec<Arc<PostingTree<R>>> = Vec::new();
        while pages.peek().is_some_and(|(page, _)| page.key == key) {
            let (page, digest) = pages.next()?;
            let (encoded_key, encoded_ordinal, block): (K, u32, PostingBlock<R>) =
                decode_page(&page.payload, digest)?;
            if encoded_key != key
                || encoded_ordinal != page.block_ordinal
                || encoded_ordinal as usize != blocks.len()
                || page.sha256 != *digest
                || page.summary != block.summary
                || block.entries.is_empty()
                || block.entries.len() > POSTING_BLOCK_SIZE
                || block.summary != summarize_entries(&block.entries)
            {
                return None;
            }
            let mut previous = blocks.last().map(|last| last.bounds.1);
            for posting in &block.entries {
                if previous.is_some_and(|last| last >= posting.row_id)
                    || posting.tf == 0
                    || index
                        .doc_meta(posting.row_id)
                        .is_none_or(|doc| doc.doc_len != posting.doc_len)
                {
                    return None;
                }
                previous = Some(posting.row_id);
            }
            blocks.push(PostingTree::leaf(block));
        }
        index
            .postings
            .insert(key, PostingTree::from_ordered_blocks(blocks));
    }
    Some(index)
}

/// Validate the complete authority stamp and the ordered content commitment.
pub fn validate_root_stamp_and_commitment<K, R>(
    ctx: &AuthorityReopenContext,
    root: &PersistedMultikeyIndexRoot<K, R>,
) -> bool {
    if root.stamp.branch_incarnation != ctx.expected_incarnation
        || root.stamp.branch_lineage != ctx.expected_lineage
        || root.stamp.domain_identity != ctx.expected_domain_identity
        || root.stamp.domain_version != ctx.expected_domain_version
        || root.stamp.basis_version > ctx.authoritative_data_basis
    {
        return false;
    }
    let Ok(expected) = compute_root_digest(&root.stamp, &root.page_digests, &root.docs_digests)
    else {
        return false;
    };
    expected == root.root_digest
}

fn compute_root_digest(
    stamp: &PersistedMultikeyIndexStamp,
    page_digests: &[[u8; 32]],
    docs_digests: &[[u8; 32]],
) -> Result<[u8; 32], String> {
    let bytes = rmp_serde::to_vec(&(stamp, page_digests, docs_digests))
        .map_err(|e| format!("encode root commitment: {e}"))?;
    Ok(Sha256::digest(&bytes).into())
}

fn encode_page<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let mut bytes = BoundedPage::default();
    rmp_serde::encode::write(&mut bytes, value).map_err(|error| error.to_string())?;
    Ok(bytes.0)
}

#[derive(Default)]
struct BoundedPage(Vec<u8>);

impl std::io::Write for BoundedPage {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_PAGE_BYTES - self.0.len() {
            return Err(std::io::Error::other(
                "persisted index page exceeds its byte limit",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn decode_page<'a, T: Deserialize<'a>>(bytes: &'a [u8], digest: &[u8; 32]) -> Option<T> {
    if bytes.len() > MAX_PAGE_BYTES || <[u8; 32]>::from(Sha256::digest(bytes)) != *digest {
        return None;
    }
    rmp_serde::from_slice(bytes).ok()
}
