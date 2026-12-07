//! Persisted sealed index pages across cold reopen under Arch Law 18
//! (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PersistedPages.lean`).
//!
//! Every persisted index root carries a cryptographic SHA-256 commitment and an
//! authority stamp `(basis_version, branch_incarnation, domain_identity, domain_version)`.
//! On corruption, domain/incarnation mismatch, or `stamp.basis_version > data_basis`,
//! reopen discards the derived pages and returns `Rebuilding` (Arch Law 18).
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufWriter, Write};
use worth_relational_contracts::internal_port::durability::binary_payload;

use super::bm25_topk::Bm25BlockSummary;
use super::posting_index::{MultikeyPostingIndex, RowDocMeta, POSTING_BLOCK_SIZE};
use packed_postings::PostingPage;

mod packed_postings;
#[cfg(test)]
mod tests;

const FORMAT_VERSION: u8 = 3;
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

/// Routing and scoring metadata for one logical block, authenticated without its body.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedPostingPageHeader<K, R> {
    pub key: K,
    pub block_ordinal: u32,
    pub bounds: (R, R),
    pub summary: Bm25BlockSummary,
}

/// Authenticated routing metadata and page identities, independent of page residency.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedMultikeyIndexManifest<K, R> {
    format_version: u8,
    pub stamp: PersistedMultikeyIndexStamp,
    pub posting_headers: Vec<PersistedPostingPageHeader<K, R>>,
    posting_directory: Vec<PostingPage>,
    pub docs_digests: Vec<[u8; 32]>,
    pub root_digest: [u8; 32],
}

/// An owned checkpoint image, with posting and document bodies in manifest order.
/// Each body is one binary string in the encoded image.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PersistedMultikeyIndexRoot<K, R> {
    pub manifest: PersistedMultikeyIndexManifest<K, R>,
    #[serde(with = "binary_payload::pages")]
    pub docs_pages: Vec<Vec<u8>>,
    #[serde(with = "binary_payload::pages")]
    pub posting_pages: Vec<Vec<u8>>,
}

impl<K: Serialize, R: Serialize> PersistedMultikeyIndexRoot<K, R> {
    /// The image's encoding, allocated once at its exact length.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut length = EncodedLength(0);
        rmp_serde::encode::write(&mut length, self).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length.0)
            .map_err(|error| error.to_string())?;
        rmp_serde::encode::write(&mut bytes, self).map_err(|error| error.to_string())?;
        Ok(bytes)
    }
}

impl<K: for<'de> Deserialize<'de>, R: for<'de> Deserialize<'de>> PersistedMultikeyIndexRoot<K, R> {
    /// Decodes an image [`Self::encode`] wrote; any other bytes are refused.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        rmp_serde::from_slice(bytes).ok()
    }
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
///
/// Each checkpoint encodes the full snapshot. Greedy packing follows key and
/// block order, so a size-changing edit can shift later page boundaries.
pub fn seal_persisted_pages<K, R>(
    index: &MultikeyPostingIndex<K, R>,
    stamp: PersistedMultikeyIndexStamp,
) -> Result<PersistedMultikeyIndexRoot<K, R>, String>
where
    K: Ord + Clone + Serialize,
    R: Copy + Ord + Serialize,
{
    let packed = packed_postings::seal(index)?;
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
    let mut manifest = PersistedMultikeyIndexManifest {
        format_version: FORMAT_VERSION,
        stamp,
        posting_headers: packed.headers,
        posting_directory: packed.directory,
        docs_digests,
        root_digest: [0; 32],
    };
    manifest.root_digest = manifest.compute_root_digest()?;
    Ok(PersistedMultikeyIndexRoot {
        manifest,
        docs_pages,
        posting_pages: packed.bodies,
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
    if !root.manifest.admits(ctx) {
        return PersistedIndexReopenOutcome::Rebuilding;
    }
    let Some(mut index) = decode_index(root) else {
        return PersistedIndexReopenOutcome::Rebuilding;
    };

    let mut covered = root.manifest.stamp.basis_version;
    for delta in wal_deltas {
        if delta.basis_version <= root.manifest.stamp.basis_version {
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
    if root.docs_pages.len() != root.manifest.docs_digests.len() {
        return None;
    }
    let mut index = MultikeyPostingIndex::new();
    let mut previous = None;
    for (page, digest) in root.docs_pages.iter().zip(&root.manifest.docs_digests) {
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

    packed_postings::decode(root, &mut index)?;
    Some(index)
}

impl<K: Serialize, R: Serialize> PersistedMultikeyIndexManifest<K, R> {
    /// Validate the authority stamp and routing commitments before reading page bodies.
    pub fn admits(&self, ctx: &AuthorityReopenContext) -> bool {
        if self.format_version != FORMAT_VERSION
            || self.stamp.branch_incarnation != ctx.expected_incarnation
            || self.stamp.branch_lineage != ctx.expected_lineage
            || self.stamp.domain_identity != ctx.expected_domain_identity
            || self.stamp.domain_version != ctx.expected_domain_version
            || self.stamp.basis_version > ctx.authoritative_data_basis
        {
            return false;
        }
        self.compute_root_digest()
            .is_ok_and(|expected| expected == self.root_digest)
    }

    fn compute_root_digest(&self) -> Result<[u8; 32], String> {
        let mut hash = Sha256::new();
        hash.update(b"worth.relational.multikey-root\0");
        // Coalesce the serializer's short writes before feeding SHA-256.
        let mut buffered = BufWriter::new(&mut hash);
        rmp_serde::encode::write(
            &mut buffered,
            &(
                self.format_version,
                &self.stamp,
                &self.posting_headers,
                &self.posting_directory,
                &self.docs_digests,
            ),
        )
        .map_err(|error| format!("encode root commitment: {error}"))?;
        buffered.flush().map_err(|error| error.to_string())?;
        drop(buffered);
        Ok(hash.finalize().into())
    }
}

fn encode_page<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let mut bytes = BoundedPage::default();
    rmp_serde::encode::write(&mut bytes, value).map_err(|error| error.to_string())?;
    Ok(bytes.0)
}

/// Counts the bytes an encoding pass would write.
struct EncodedLength(usize);

impl std::io::Write for EncodedLength {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct BoundedPage(Vec<u8>);

impl BoundedPage {
    fn fits(&self, bytes: usize) -> bool {
        bytes <= MAX_PAGE_BYTES - self.0.len()
    }
}

impl std::io::Write for BoundedPage {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if !self.fits(bytes.len()) {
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
    verify_page(bytes, digest)?;
    rmp_serde::from_slice(bytes).ok()
}

fn verify_page(bytes: &[u8], digest: &[u8; 32]) -> Option<()> {
    (bytes.len() <= MAX_PAGE_BYTES && <[u8; 32]>::from(Sha256::digest(bytes)) == *digest)
        .then_some(())
}
