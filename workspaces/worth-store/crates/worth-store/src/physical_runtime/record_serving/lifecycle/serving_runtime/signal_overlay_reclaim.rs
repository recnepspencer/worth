//! Reclaim optional pages for retired branches and superseded program heads.
use worth_execution::{ExecutionRequest, MapKernelContext, WorkCeilingDenial};
use worth_foundational::facade::DurableProductBranchIncarnation;
use worth_store_physical_backend::{ArtifactTreeDirectory, ArtifactTreeFile, ArtifactTreeMedia};
use worth_store_physical_format::store_namespace::NamespaceEntryType;

use super::{
    signal_overlay::{
        signal_overlay_branch, signal_overlay_family, signal_overlay_head, VolatileOverlayHead,
    },
    ServingPhysicalRuntime,
};
use crate::physical_runtime::{
    PhysicalReclaimBudget, PhysicalReclaimPass, PhysicalReclaimPassEnd as End,
    PhysicalRetirementDenial as Denial,
};

impl ServingPhysicalRuntime {
    /// Cache discovery is unnecessary on Homes that have never published a page.
    pub fn has_signal_overlay_roots(&self) -> bool {
        let Ok(_operation) = self.fence.enter_op() else {
            return false;
        };
        let Some(family) = signal_overlay_family() else {
            return false;
        };
        let media = self.signal_overlay_media();
        match media.directory_exists(&family) {
            Ok(false) => false,
            Ok(true) => !matches!(media.first_entry(&family), Ok(None)),
            Err(_) => true,
        }
    }

    /// World and the Home installation supply exact discarded page roots.
    /// This pass removes at most one confined artifact at a time and leaves
    /// earlier durable removals in place if the request stops.
    pub fn reclaim_discarded_signal_overlays(
        &self,
        request: &ExecutionRequest<'_, '_>,
        budget: PhysicalReclaimBudget,
        retired: impl Iterator<Item = DurableProductBranchIncarnation>,
        superseded: impl Iterator<Item = VolatileOverlayHead>,
    ) -> Result<PhysicalReclaimPass, (PhysicalReclaimPass, WorkCeilingDenial)> {
        let mut pass = PhysicalReclaimPass {
            retired_artifacts: 0,
            retired_bytes: 0,
            discovered_superseded: 0,
            end: End::Drained,
        };
        let result = request.run_native_with_checkpoint(|work| {
            self.reclaim_overlay_roots(budget, retired, superseded, &mut pass, work)
        });
        let (outcome, _) = result.map_err(|cause| (pass, cause))?;
        pass.end = outcome.map_err(|cause| (pass, cause))?;
        Ok(pass)
    }

    fn reclaim_overlay_roots(
        &self,
        budget: PhysicalReclaimBudget,
        retired: impl Iterator<Item = DurableProductBranchIncarnation>,
        superseded: impl Iterator<Item = VolatileOverlayHead>,
        pass: &mut PhysicalReclaimPass,
        work: &mut MapKernelContext<'_, '_>,
    ) -> Result<End, WorkCeilingDenial> {
        let Ok(_operation) = self.fence.enter_op() else {
            return Ok(End::Denied(Denial::Waiting));
        };
        let Some(family) = signal_overlay_family() else {
            return Ok(End::Denied(Denial::Delete));
        };
        let Some(_publication) = self.claim_signal_overlay_publication() else {
            return Ok(End::Denied(Denial::Waiting));
        };
        let store = self.store_identity();
        let media = self.signal_overlay_media();
        for retired in retired {
            checkpoint(work)?;
            if retired.owner().home().bytes() != store.bytes() {
                return Ok(End::Denied(Denial::Delete));
            }
            let Some(branch) = signal_overlay_branch(&family, retired) else {
                return Ok(End::Denied(Denial::Delete));
            };
            let end = reclaim_root(&media, budget, pass, work, || {
                next_branch_removal(&media, &branch)
            })?;
            if end != End::Drained {
                return Ok(end);
            }
        }
        for overlay in superseded {
            checkpoint(work)?;
            if overlay.branch().owner().home().bytes() != store.bytes() {
                return Ok(End::Denied(Denial::Delete));
            }
            let Some(head) = signal_overlay_branch(&family, overlay.branch())
                .and_then(|branch| signal_overlay_head(&branch, overlay))
            else {
                return Ok(End::Denied(Denial::Delete));
            };
            let end = reclaim_root(&media, budget, pass, work, || {
                if !media.directory_exists(&head).map_err(|_| Denial::Delete)? {
                    return Ok(None);
                }
                next_head_removal(&media, &head).map(Some)
            })?;
            if end != End::Drained {
                return Ok(end);
            }
        }
        Ok(End::Drained)
    }
}

fn reclaim_root(
    media: &ArtifactTreeMedia<'_>,
    budget: PhysicalReclaimBudget,
    pass: &mut PhysicalReclaimPass,
    work: &mut MapKernelContext<'_, '_>,
    mut next: impl FnMut() -> Result<Option<OverlayRemoval>, Denial>,
) -> Result<End, WorkCeilingDenial> {
    loop {
        checkpoint(work)?;
        let artifact = match next() {
            Ok(None) => return Ok(End::Drained),
            Ok(Some(artifact)) => artifact,
            Err(denial) => return Ok(End::Denied(denial)),
        };
        let bytes = artifact.bytes();
        if !budget.admits(pass, bytes) {
            return Ok(End::BudgetExhausted);
        }
        if let Err(denial) = artifact.remove(media) {
            return Ok(End::Denied(denial));
        }
        pass.retired_artifacts += 1;
        pass.retired_bytes += bytes;
    }
}

fn checkpoint(work: &mut MapKernelContext<'_, '_>) -> Result<(), WorkCeilingDenial> {
    if work.has_accounting() {
        work.checkpoint(1)
    } else {
        work.poll()
    }
    .map_err(WorkCeilingDenial::Stopped)
}

enum OverlayRemoval {
    Page(ArtifactTreeFile, u64),
    EmptyDirectory(ArtifactTreeDirectory),
}

impl OverlayRemoval {
    fn bytes(&self) -> u64 {
        match self {
            Self::Page(_, bytes) => *bytes,
            Self::EmptyDirectory(_) => 0,
        }
    }

    fn remove(self, media: &ArtifactTreeMedia<'_>) -> Result<(), Denial> {
        match self {
            Self::Page(file, _) => media.remove_file_durably(&file),
            Self::EmptyDirectory(directory) => media.remove_empty_directory_durably(&directory),
        }
        .map_err(|_| Denial::Delete)
    }
}

fn next_branch_removal(
    media: &ArtifactTreeMedia<'_>,
    branch: &ArtifactTreeDirectory,
) -> Result<Option<OverlayRemoval>, Denial> {
    if !media.directory_exists(branch).map_err(|_| Denial::Delete)? {
        return Ok(None);
    }
    let Some(head) = media.first_entry(branch).map_err(|_| Denial::Delete)? else {
        return Ok(Some(OverlayRemoval::EmptyDirectory(branch.clone())));
    };
    if head.entry_type() != NamespaceEntryType::Directory {
        return Err(Denial::Delete);
    }
    let name = head.name().to_str().ok_or(Denial::Delete)?;
    let (commit, schema) = name.split_once('-').ok_or(Denial::Delete)?;
    if !hex_coordinate(commit, 16) || !hex_coordinate(schema, 64) {
        return Err(Denial::Delete);
    }
    let head = branch.child(name).map_err(|_| Denial::Delete)?;
    next_head_removal(media, &head).map(Some)
}

fn next_head_removal(
    media: &ArtifactTreeMedia<'_>,
    head: &ArtifactTreeDirectory,
) -> Result<OverlayRemoval, Denial> {
    let Some(page) = media.first_entry(head).map_err(|_| Denial::Delete)? else {
        return Ok(OverlayRemoval::EmptyDirectory(head.clone()));
    };
    if page.entry_type() != NamespaceEntryType::RegularFile {
        return Err(Denial::Delete);
    }
    let name = page.name().to_str().ok_or(Denial::Delete)?;
    let (coordinates, extension) = name.split_once('.').ok_or(Denial::Delete)?;
    let (scope, slot) = coordinates.split_once('-').ok_or(Denial::Delete)?;
    if !hex_coordinate(scope, 64)
        || !hex_coordinate(slot, 8)
        || !matches!(extension, "page" | "pending")
    {
        return Err(Denial::Delete);
    }
    let page = head.file(name).map_err(|_| Denial::Delete)?;
    let bytes = media.file_length(&page).map_err(|_| Denial::Delete)?;
    Ok(OverlayRemoval::Page(page, bytes))
}

fn hex_coordinate(coordinate: &str, width: usize) -> bool {
    coordinate.len() == width
        && coordinate
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
