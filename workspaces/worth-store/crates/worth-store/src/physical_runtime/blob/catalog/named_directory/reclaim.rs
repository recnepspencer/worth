use std::ops::Bound;
use std::sync::atomic::Ordering;

use crate::physical_runtime::blob::{BlobError, BlobKey, BlobNamespace, BlobReclaimReport};

use super::super::maintenance::ExistingCellEdit;
use super::super::named_dedupe::ChunkCustody;
use super::super::named_index::NamedIndex;
use super::super::named_root::NamedCatalogRoots;
use super::upload::ReferenceChanges;
use super::{selected_manifest, CatalogKey, DirectoryBlobStore};

impl DirectoryBlobStore<'_> {
    pub fn delete(&self, ns: &BlobNamespace, key: &BlobKey) -> Result<bool, BlobError> {
        let mut commit = self.begin_edit()?;
        let reader = commit.reader()?;
        let mut roots = NamedCatalogRoots::load(&reader)?;
        let key = CatalogKey::object(ns, key);
        let Some((record, manifest)) = selected_manifest(&reader, roots.objects, key.as_bytes())?
        else {
            return Ok(false);
        };
        let mut replaced = Vec::new();
        let mut changes = ReferenceChanges::default();
        changes.remove_manifest(&reader, record, manifest, &mut replaced)?;
        drop(reader);
        NamedIndex::Objects.edit_existing(
            &mut commit,
            &mut roots.objects,
            &mut replaced,
            &[ExistingCellEdit {
                key: key.into_bytes(),
                value: None,
            }],
        )?;
        changes.apply(&mut commit, &mut roots, &mut replaced)?;
        commit.publish(roots, replaced)?;
        Ok(true)
    }

    pub fn reclaim_unreferenced(&self, max_steps: usize) -> Result<BlobReclaimReport, BlobError> {
        let mut report = BlobReclaimReport::default();
        if max_steps == 0 {
            return Ok(report);
        }
        let mut commit = self.begin_edit()?;
        if self.runtime.named_blob_holds().load(Ordering::Acquire) != 0 {
            return Ok(report);
        }
        let reader = commit.reader()?;
        let mut roots = NamedCatalogRoots::load(&reader)?;
        let mut cursor = self.runtime.named_blob_reclaim_cursor();
        let lower = cursor
            .as_ref()
            .map_or(Bound::Unbounded, |key| Bound::Excluded(key.as_slice()));
        let mut rows = NamedIndex::Chunks.page(&reader, roots.chunks, lower, &[], max_steps)?;
        if rows.is_empty() && cursor.is_some() {
            rows =
                NamedIndex::Chunks.page(&reader, roots.chunks, Bound::Unbounded, &[], max_steps)?;
        }
        drop(reader);
        let mut replaced = Vec::new();
        let mut last = None;
        let mut edits = Vec::new();
        for (key, value) in rows {
            last = Some(
                key.as_slice()
                    .try_into()
                    .map_err(|_| BlobError::StorageUnavailable)?,
            );
            let chunk = ChunkCustody::decode(&value)?;
            if chunk.references != 0 {
                continue;
            }
            edits.push(ExistingCellEdit { key, value: None });
            replaced.push(chunk.record);
            report.reclaimed_chunks += 1;
            report.reclaimed_bytes += u64::from(chunk.bytes);
        }
        if !edits.is_empty() {
            NamedIndex::Chunks.edit_existing(
                &mut commit,
                &mut roots.chunks,
                &mut replaced,
                &edits,
            )?;
            commit.publish(roots, replaced)?;
        }
        *cursor = last;
        Ok(report)
    }
}
