use std::ops::Bound;
use std::sync::atomic::{AtomicUsize, Ordering};

use worth_store_physical_format::PersistedRecordIdentity;

use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, PhysicalRecordReader,
    ServingPhysicalRuntime,
};

use super::super::object_store::address::CatalogKey;
use super::super::{BlobError, BlobHead, BlobKey, BlobListPage, BlobNamespace, BlobPutOptions};
use super::named_commit::{named_scratch_anchor, CatalogCommit};
use super::named_index::NamedIndex;
use super::named_manifest::NamedBlobManifest;
use super::named_root::{decode_locator, named_catalog_anchor, NamedCatalogRoots};

mod read;
mod reclaim;
mod upload;

pub use read::DirectoryBlobReader;
pub use upload::DirectoryBlobWriteSession;

/// The named object capability of a serving directory, with the directory's
/// admitted record placement carried into each durable operation.
#[derive(Clone, Copy)]
pub struct DirectoryBlobStore<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
}

impl ServingPhysicalRuntime {
    pub fn blob_store(
        &self,
        placement: AdmittedRecordPlacementPolicy,
    ) -> Result<DirectoryBlobStore<'_>, BlobError> {
        self.blobs().map_err(|_| BlobError::StorageUnavailable)?;
        if [named_catalog_anchor(), named_scratch_anchor()]
            .into_iter()
            .any(|name| self.journal_registry().reserves(name))
        {
            return Err(BlobError::StorageUnavailable);
        }
        Ok(DirectoryBlobStore {
            runtime: self,
            placement,
        })
    }
}

impl<'runtime> DirectoryBlobStore<'runtime> {
    pub fn put(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
        bytes: &[u8],
        options: BlobPutOptions,
    ) -> Result<BlobHead, BlobError> {
        let mut upload = self.begin_put(ns, key, options)?;
        upload.write_chunk(bytes)?;
        upload.commit()
    }

    pub fn head(&self, ns: &BlobNamespace, key: &BlobKey) -> Result<Option<BlobHead>, BlobError> {
        let reader = self.reader()?;
        let roots = NamedCatalogRoots::load(&reader)?;
        let key = CatalogKey::object(ns, key);
        Ok(selected_manifest(&reader, roots.objects, key.as_bytes())?
            .map(|(_, manifest)| manifest.head))
    }

    pub fn open_read(
        &self,
        ns: &BlobNamespace,
        key: &BlobKey,
    ) -> Result<Option<DirectoryBlobReader<'runtime>>, BlobError> {
        let (reader, hold) = self.held_reader()?;
        let roots = NamedCatalogRoots::load(&reader)?;
        let key = CatalogKey::object(ns, key);
        Ok(selected_manifest(&reader, roots.objects, key.as_bytes())?
            .map(|(_, manifest)| DirectoryBlobReader::new(self.runtime, reader, hold, manifest)))
    }

    pub fn list_prefix(
        &self,
        ns: &BlobNamespace,
        prefix: &str,
        after: Option<&BlobKey>,
        limit: usize,
    ) -> Result<BlobListPage, BlobError> {
        BlobKey::validate_prefix(prefix)?;
        if limit == 0 {
            return Ok(BlobListPage {
                items: Vec::new(),
                next_cursor: None,
            });
        }
        let reader = self.reader()?;
        let roots = NamedCatalogRoots::load(&reader)?;
        let prefix = CatalogKey::prefix(ns, prefix);
        let after = after.map(|key| CatalogKey::object(ns, key));
        let lower = match after.as_ref() {
            Some(after) if after >= &prefix => Bound::Excluded(after.as_bytes()),
            _ => Bound::Included(prefix.as_bytes()),
        };
        let mut rows = NamedIndex::Objects.page(
            &reader,
            roots.objects,
            lower,
            prefix.as_bytes(),
            limit.saturating_add(1),
        )?;
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        let items: Vec<_> = rows
            .into_iter()
            .map(|(key, value)| {
                manifest_at(&reader, &key, &value).map(|(_, manifest)| manifest.head)
            })
            .collect::<Result<_, _>>()?;
        let next_cursor = if has_more {
            items.last().map(|head| head.key.clone())
        } else {
            None
        };
        Ok(BlobListPage { items, next_cursor })
    }

    fn begin_edit(&self) -> Result<CatalogCommit<'runtime>, BlobError> {
        let deadline =
            PhysicalMutationDeadline::after_milliseconds(120_000).expect("nonzero upload deadline");
        CatalogCommit::begin(self.runtime, self.placement, deadline)
    }

    fn reader(&self) -> Result<PhysicalRecordReader, BlobError> {
        if self.runtime.named_blob_unresolved().load(Ordering::Acquire) {
            return Err(BlobError::StorageUnavailable);
        }
        self.runtime
            .blobs()
            .map_err(|_| BlobError::StorageUnavailable)?;
        self.runtime
            .records()
            .map_err(|_| BlobError::StorageUnavailable)
    }

    fn held_reader(&self) -> Result<(PhysicalRecordReader, BlobHold<'runtime>), BlobError> {
        let _guard = self.runtime.lock_blob_index_publication();
        let reader = self.reader()?;
        let hold = BlobHold::new(self.runtime.named_blob_holds())?;
        Ok((reader, hold))
    }
}

fn selected_manifest(
    reader: &PhysicalRecordReader,
    root: Option<PersistedRecordIdentity>,
    key: &[u8],
) -> Result<Option<(PersistedRecordIdentity, NamedBlobManifest)>, BlobError> {
    NamedIndex::Objects
        .point(reader, root, key)?
        .as_deref()
        .map(|value| manifest_at(reader, key, value))
        .transpose()
}

fn manifest_at(
    reader: &PhysicalRecordReader,
    key: &[u8],
    value: &[u8],
) -> Result<(PersistedRecordIdentity, NamedBlobManifest), BlobError> {
    let record = decode_locator(value)?.ok_or(BlobError::StorageUnavailable)?;
    Ok((record, NamedBlobManifest::read(reader, key, record)?))
}

struct BlobHold<'runtime>(&'runtime AtomicUsize);

impl<'runtime> BlobHold<'runtime> {
    fn new(count: &'runtime AtomicUsize) -> Result<Self, BlobError> {
        let mut current = count.load(Ordering::Acquire);
        loop {
            let next = current
                .checked_add(1)
                .ok_or(BlobError::StorageUnavailable)?;
            match count.compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Ok(Self(count)),
                Err(observed) => current = observed,
            }
        }
    }
}

impl Drop for BlobHold<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}
