use std::ops::Bound;
use std::sync::atomic::Ordering;

use worth_execution::{ExecutionRequest, WorkCeilingDenial};

use crate::physical_runtime::blob::{BlobError, BlobKey, BlobNamespace, BlobReclaimReport};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalReclaimBudget, PhysicalReclaimPass,
    PhysicalReclaimPassEnd, PhysicalRetirementDenial, ServingPhysicalRuntime,
};

use super::super::maintenance::ExistingCellEdit;
use super::super::named_commit::named_scratch_anchor;
use super::super::named_dedupe::ChunkCustody;
use super::super::named_index::NamedIndex;
use super::super::named_root::{named_catalog_anchor, NamedCatalogRoots};
use super::upload::ReferenceChanges;
use super::{selected_manifest, CatalogKey, DirectoryBlobStore};

const MAXIMUM_MAINTENANCE_CHUNKS: usize = 64;

impl ServingPhysicalRuntime {
    /// Releases unreferenced named chunks into the same displaced-extent
    /// reclamation path as other Store records.
    pub fn reclaim_with_named_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        budget: PhysicalReclaimBudget,
        placement: AdmittedRecordPlacementPolicy,
    ) -> Result<PhysicalReclaimPass, (PhysicalReclaimPass, WorkCeilingDenial)> {
        if budget.max_artifacts() == 0 || budget.max_bytes() == 0 || !self.has_named_blob_roots() {
            return self.reclaim_within_request(request, budget);
        }
        let Ok(blobs) = self.blob_store(placement) else {
            return Ok(refused_pass(PhysicalRetirementDenial::Unresolved));
        };
        let steps = budget
            .max_artifacts()
            .min(MAXIMUM_MAINTENANCE_CHUNKS as u64) as usize;
        let catalog = match self.run_maintenance(request, |scope| {
            blobs.release_unreferenced(steps, budget.max_bytes(), &mut || scope.admit())
        }) {
            Ok(Ok(Ok(progress))) => progress,
            Ok(Ok(Err(ReleaseFailure::Blob(_)))) => {
                return Ok(refused_pass(PhysicalRetirementDenial::Unresolved));
            }
            Ok(Err(_)) => return Ok(refused_pass(PhysicalRetirementDenial::Waiting)),
            Ok(Ok(Err(ReleaseFailure::Execution(cause)))) | Err(cause) => {
                return Err((refused_pass(PhysicalRetirementDenial::Waiting), cause));
            }
        };
        self.reclaim_within_request(request, budget)
            .map(|pass| catalog.join(pass))
            .map_err(|(pass, cause)| (catalog.join(pass), cause))
    }

    fn has_named_blob_roots(&self) -> bool {
        self.admit_parts().is_ok_and(|parts| {
            let root = parts.publication.committed_snapshot();
            let anchors = root.record_anchor_table();
            anchors.get(named_catalog_anchor()).is_some()
                || anchors.get(named_scratch_anchor()).is_some()
        })
    }
}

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
        match self.release_unreferenced(max_steps, u64::MAX, &mut || Ok(())) {
            Ok(progress) => Ok(progress.released),
            Err(ReleaseFailure::Blob(cause)) => Err(cause),
            Err(ReleaseFailure::Execution(_)) => unreachable!("unfunded blob release never stops"),
        }
    }

    fn release_unreferenced(
        &self,
        max_steps: usize,
        max_bytes: u64,
        admit: &mut dyn FnMut() -> Result<(), WorkCeilingDenial>,
    ) -> Result<CatalogReclaimProgress, ReleaseFailure> {
        let mut progress = CatalogReclaimProgress::empty();
        if max_steps == 0 || max_bytes == 0 {
            return Ok(progress);
        }
        admit().map_err(ReleaseFailure::Execution)?;
        let mut commit = self.begin_edit()?;
        if self.runtime.named_blob_holds().load(Ordering::Acquire) != 0 {
            progress.end = PhysicalReclaimPassEnd::Denied(PhysicalRetirementDenial::Protected);
            return Ok(progress);
        }
        let reader = commit.reader()?;
        let mut roots = NamedCatalogRoots::load(&reader)?;
        let mut cursor = self.runtime.named_blob_reclaim_cursor();
        let lower = cursor
            .as_ref()
            .map_or(Bound::Unbounded, |key| Bound::Excluded(key.as_slice()));
        let rows = NamedIndex::Chunks.page(&reader, roots.chunks, lower, &[], max_steps)?;
        if rows.len() == max_steps {
            progress.end = PhysicalReclaimPassEnd::BudgetExhausted;
        }
        drop(reader);
        let mut replaced = Vec::new();
        let mut last = *cursor;
        let mut edits = Vec::new();
        for (key, value) in rows {
            admit().map_err(ReleaseFailure::Execution)?;
            progress.examined += 1;
            let chunk = ChunkCustody::decode(&value)?;
            let bytes = u64::from(chunk.bytes);
            if chunk.references == 0 && bytes > max_bytes - progress.released.reclaimed_bytes {
                progress.end = PhysicalReclaimPassEnd::BudgetExhausted;
                break;
            }
            last = Some(
                key.as_slice()
                    .try_into()
                    .map_err(|_| BlobError::StorageUnavailable)?,
            );
            if chunk.references != 0 {
                continue;
            }
            edits.push(ExistingCellEdit { key, value: None });
            replaced.push(chunk.record);
            progress.released.reclaimed_chunks += 1;
            progress.released.reclaimed_bytes += bytes;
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
        *cursor = if progress.end == PhysicalReclaimPassEnd::Drained {
            None
        } else {
            last
        };
        Ok(progress)
    }
}

struct CatalogReclaimProgress {
    released: BlobReclaimReport,
    examined: u64,
    end: PhysicalReclaimPassEnd,
}

impl CatalogReclaimProgress {
    fn empty() -> Self {
        Self {
            released: BlobReclaimReport::default(),
            examined: 0,
            end: PhysicalReclaimPassEnd::Drained,
        }
    }

    fn join(&self, mut physical: PhysicalReclaimPass) -> PhysicalReclaimPass {
        physical.discovered_superseded = physical.discovered_superseded.max(self.examined);
        if physical.end == PhysicalReclaimPassEnd::Drained {
            physical.end = self.end;
        }
        physical
    }
}

enum ReleaseFailure {
    Blob(BlobError),
    Execution(WorkCeilingDenial),
}

fn refused_pass(denial: PhysicalRetirementDenial) -> PhysicalReclaimPass {
    PhysicalReclaimPass {
        retired_artifacts: 0,
        retired_bytes: 0,
        discovered_superseded: 0,
        end: PhysicalReclaimPassEnd::Denied(denial),
    }
}

impl From<BlobError> for ReleaseFailure {
    fn from(cause: BlobError) -> Self {
        Self::Blob(cause)
    }
}
