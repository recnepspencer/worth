//! Confined optional Signal pages, outside the authoritative Store journals.
use super::ServingPhysicalRuntime;
use worth_execution::ExecutionRequest;
use worth_signal::facade::durability::{
    DisclosureScopeKey, EncodedSignalOverlayPage, SignalOverlayBasis, SignalOverlayPage,
    SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
};
use worth_store_physical_backend::{
    ArtifactTreeDirectory, ArtifactTreeFailureKind, ArtifactTreeMedia,
};

struct SignalOverlayTree<'a> {
    media: ArtifactTreeMedia<'a>,
    family: ArtifactTreeDirectory,
    branch: ArtifactTreeDirectory,
    head: ArtifactTreeDirectory,
}

impl ServingPhysicalRuntime {
    /// Inspect a bounded, checksum-bound page. Bad or unavailable bytes are a
    /// cache miss. The caller retains the exact authoritative read basis.
    pub fn inspect_signal_overlay_page<R>(
        &self,
        basis: SignalOverlayBasis,
        scope: DisclosureScopeKey,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
        inspect: impl FnOnce(SignalOverlayPage<'_>) -> Option<R>,
    ) -> Option<R> {
        let (_memory, bytes) = self.read_signal_overlay_page(basis, scope, slot, request)?;
        inspect(SignalOverlayPage::readmit(basis, scope, &bytes, request)?)
    }

    /// Replace a single leaf. Interrupted publication can drop the cache;
    /// neither the authoritative root nor its sequence changes here. The
    /// owner checks branch residency under the same lock used by reclamation.
    pub fn persist_signal_overlay_page(
        &self,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
        encoded: &EncodedSignalOverlayPage,
        branch_is_retained: impl FnOnce() -> bool,
    ) -> Option<()> {
        request.consult().ok()?;
        let _publication = self.signal_overlay_publication.try_lock().ok()?;
        if !branch_is_retained() {
            return None;
        }
        let SignalOverlayTree {
            media,
            family,
            branch,
            head,
        } = self.signal_overlay_tree(encoded.basis())?;
        let scope = encoded.scope().0.render_hex();
        let page = head.file(format!("{scope}-{slot:08x}.page")).ok()?;
        prepare_directory(&media, &ArtifactTreeDirectory::families(), &family)?;
        prepare_directory(&media, &family, &branch)?;
        prepare_directory(&media, &branch, &head)?;

        let temporary = head.file(format!("{scope}-{slot:08x}.pending")).ok()?;
        // Reuse the same confined staging name. A completed replacement and
        // a torn staging write both leave an independently valid leaf or miss.
        if media.file_exists(&temporary).ok()? {
            media.remove_file_durably(&temporary).ok()?;
        }
        media.write_new(&temporary, encoded.bytes()).ok()?;
        media.synchronize_file(&temporary).ok()?;
        request.consult().ok()?;
        media.replace(&temporary, &page).ok()?;
        media.synchronize_directory(&head).ok()
    }

    fn read_signal_overlay_page(
        &self,
        basis: SignalOverlayBasis,
        scope: DisclosureScopeKey,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
    ) -> Option<(Option<worth_execution::ExecutionMemoryReservation>, Vec<u8>)> {
        let SignalOverlayTree { media, head, .. } = self.signal_overlay_tree(basis)?;
        let scope = scope.0.render_hex();
        let page = head.file(format!("{scope}-{slot:08x}.page")).ok()?;
        request.consult().ok()?;
        let length = media.file_length(&page).ok()?;
        if length > SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES as u64 {
            return None;
        }
        let memory = request.reserve_retained_memory(length).ok()?;
        let bytes = media.read_bounded(&page, length).ok()?;
        Some((memory, bytes))
    }

    fn signal_overlay_tree(&self, basis: SignalOverlayBasis) -> Option<SignalOverlayTree<'_>> {
        let branch = basis.branch();
        if branch.owner().home().bytes() != self.store_identity().bytes() {
            return None;
        }
        let media = self.signal_overlay_media();
        let family = signal_overlay_family()?;
        let branch = signal_overlay_branch(&family, branch)?;
        // A fork can still read its captured predecessor after the base head
        // moves. Other versions of the same slot have different roots.
        let head = signal_overlay_head(&branch, basis)?;
        Some(SignalOverlayTree {
            media,
            family,
            branch,
            head,
        })
    }

    pub(super) fn signal_overlay_media(&self) -> ArtifactTreeMedia<'_> {
        self.parts
            .work_runtime
            .executor
            .record_serving_media()
            .artifact_tree()
    }
}

pub(super) fn signal_overlay_family() -> Option<ArtifactTreeDirectory> {
    ArtifactTreeDirectory::families()
        .child("signal-overlays")
        .ok()
}

pub(super) fn signal_overlay_branch(
    family: &ArtifactTreeDirectory,
    branch: worth_foundational::facade::DurableProductBranchIncarnation,
) -> Option<ArtifactTreeDirectory> {
    family
        .child(&format!(
            "{:016x}-{:016x}",
            branch.owner().slot().get(),
            branch.ordinal()
        ))
        .ok()
}

pub(super) fn signal_overlay_head(
    branch: &ArtifactTreeDirectory,
    basis: SignalOverlayBasis,
) -> Option<ArtifactTreeDirectory> {
    branch
        .child(&format!(
            "{:016x}-{}",
            basis.head_commit().ordinal(),
            basis.schema_version().0.render_hex(),
        ))
        .ok()
}

fn prepare_directory(
    tree: &ArtifactTreeMedia<'_>,
    parent: &ArtifactTreeDirectory,
    directory: &ArtifactTreeDirectory,
) -> Option<()> {
    match tree.create_directory(directory) {
        Ok(()) => tree.synchronize_directory(parent).ok(),
        Err(cause) if cause.kind() == ArtifactTreeFailureKind::AlreadyExists => Some(()),
        Err(_) => None,
    }
}
