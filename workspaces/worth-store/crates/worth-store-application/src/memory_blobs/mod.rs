//! Object catalog and chunk custody for an in-memory Store Home.

use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_store::physical_runtime::{
    BlobError, BlobEtag, BlobHead, BlobKey, BlobListPage, BlobNamespace, BlobPutOptions,
    BlobReclaimReport,
};

mod reader;
mod upload;
pub use reader::MemoryBlobReader;
pub use upload::MemoryBlobWriteSession;

#[cfg(test)]
mod tests;

const CHUNK_BYTES: usize = 256 * 1024;

type Chunk = Arc<Vec<u8>>;

struct Manifest {
    head: BlobHead,
    chunks: Vec<Chunk>,
}

#[derive(Default)]
struct Catalog {
    objects: BTreeMap<BlobNamespace, BTreeMap<BlobKey, Arc<Manifest>>>,
    chunks: BTreeMap<BlobEtag, Chunk>,
    generation: u64,
    reclaim_cursor: Option<BlobEtag>,
}

/// An in-memory object store. Readers and uploads retain their chunks across
/// deletion and reclamation.
#[derive(Default)]
pub struct MemoryBlobStore {
    catalog: Mutex<Catalog>,
}

impl MemoryBlobStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
        bytes: &[u8],
        opts: BlobPutOptions,
    ) -> Result<BlobHead, BlobError> {
        let mut upload = self.begin_put(ns, key, opts)?;
        upload.write_chunk(bytes)?;
        upload.commit()
    }

    pub fn head(&self, ns: &BlobNamespace, key: &BlobKey) -> Result<Option<BlobHead>, BlobError> {
        Ok(self.catalog().get(ns, key).map(|value| value.head.clone()))
    }

    pub fn open_read(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
    ) -> Result<Option<MemoryBlobReader>, BlobError> {
        Ok(self
            .catalog()
            .get(ns, key)
            .cloned()
            .map(MemoryBlobReader::new))
    }

    /// Seeks directly to the prefix or exclusive cursor in the namespace's
    /// B-tree and visits at most one item beyond the requested page.
    pub fn list_prefix(
        &self,
        ns: &BlobNamespace,
        prefix: &str,
        after: Option<&BlobKey>,
        limit: usize,
    ) -> Result<BlobListPage, BlobError> {
        BlobKey::validate_prefix(prefix)?;
        let mut items = Vec::new();
        let mut next_cursor = None;
        let catalog = self.catalog();
        if let Some(objects) = catalog.objects.get(ns).filter(|_| limit > 0) {
            let lower = match after.map(BlobKey::as_str) {
                Some(after) if after >= prefix => Excluded(after),
                _ => Included(prefix),
            };
            for (key, manifest) in objects.range::<str, _>((lower, Unbounded)) {
                if !key.as_str().starts_with(prefix) {
                    break;
                }
                if items.len() == limit {
                    next_cursor = items.last().map(|head: &BlobHead| head.key.clone());
                    break;
                }
                items.push(manifest.head.clone());
            }
        }
        Ok(BlobListPage { items, next_cursor })
    }

    pub fn delete(&self, ns: &BlobNamespace, key: &BlobKey) -> Result<bool, BlobError> {
        let mut catalog = self.catalog();
        let Some(objects) = catalog.objects.get_mut(ns) else {
            return Ok(false);
        };
        let deleted = objects.remove(key).is_some();
        if objects.is_empty() {
            catalog.objects.remove(ns);
        }
        Ok(deleted)
    }

    /// Visits at most `max_steps` chunk entries and remembers its position
    /// across calls so retained chunks cannot starve later entries.
    pub fn reclaim_unreferenced(&self, max_steps: usize) -> Result<BlobReclaimReport, BlobError> {
        let mut catalog = self.catalog();
        let mut report = BlobReclaimReport::default();
        for _ in 0..max_steps.min(catalog.chunks.len()) {
            let lower = catalog.reclaim_cursor.map_or(Unbounded, Excluded);
            let Some((&digest, chunk)) = catalog
                .chunks
                .range((lower, Unbounded))
                .next()
                .or_else(|| catalog.chunks.first_key_value())
            else {
                break;
            };
            let unreferenced = Arc::strong_count(chunk) == 1;
            catalog.reclaim_cursor = Some(digest);
            if unreferenced {
                let removed = catalog.chunks.remove(&digest).expect("selected chunk");
                report.reclaimed_chunks += 1;
                report.reclaimed_bytes += removed.len() as u64;
            }
        }
        Ok(report)
    }

    fn catalog(&self) -> MutexGuard<'_, Catalog> {
        self.catalog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Catalog {
    fn get(&self, ns: &BlobNamespace, key: &BlobKey) -> Option<&Arc<Manifest>> {
        self.objects.get(ns)?.get(key)
    }
}
