//! Confined optional Signal pages, outside the authoritative Store journals.
use super::ServingPhysicalRuntime;
use worth_execution::ExecutionRequest;
use worth_signal::facade::durability::{
    EncodedSignalOverlayPage, SignalOverlayBasis, SignalOverlayPage,
    SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES,
};
use worth_store_physical_backend::{
    ArtifactTreeDirectory, ArtifactTreeFailureKind, ArtifactTreeMedia,
};

impl ServingPhysicalRuntime {
    /// Inspect a bounded, checksum-bound page. Bad or unavailable bytes are a
    /// cache miss. The caller retains the exact authoritative read basis.
    pub fn inspect_signal_overlay_page<R>(
        &self,
        basis: SignalOverlayBasis,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
        inspect: impl FnOnce(SignalOverlayPage<'_>) -> Option<R>,
    ) -> Option<R> {
        let (_memory, bytes) = self.read_signal_overlay_page(basis, slot, request)?;
        inspect(SignalOverlayPage::readmit(basis, &bytes, request)?)
    }

    /// Replace a single leaf. Interrupted publication can drop the cache;
    /// neither the authoritative root nor its sequence changes here.
    pub fn persist_signal_overlay_page(
        &self,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
        encoded: &EncodedSignalOverlayPage,
    ) -> Option<()> {
        request.consult().ok()?;
        let _publication = self.signal_overlay_publication.try_lock().ok()?;
        let (tree, family, branch) = self.signal_overlay_directory(encoded.basis())?;
        let page = branch.file(format!("{slot:08x}.page")).ok()?;
        prepare_directory(&tree, &ArtifactTreeDirectory::families(), &family)?;
        prepare_directory(&tree, &family, &branch)?;

        let temporary = branch.file(format!("{slot:08x}.pending")).ok()?;
        // Reuse the same confined staging name. A completed replacement and
        // a torn staging write both leave an independently valid leaf or miss.
        if tree.file_exists(&temporary).ok()? {
            tree.remove_file_durably(&temporary).ok()?;
        }
        tree.write_new(&temporary, encoded.bytes()).ok()?;
        tree.synchronize_file(&temporary).ok()?;
        request.consult().ok()?;
        tree.replace(&temporary, &page).ok()?;
        tree.synchronize_directory(&branch).ok()
    }

    fn read_signal_overlay_page(
        &self,
        basis: SignalOverlayBasis,
        slot: u32,
        request: &ExecutionRequest<'_, '_>,
    ) -> Option<(Option<worth_execution::ExecutionMemoryReservation>, Vec<u8>)> {
        let (tree, _, branch) = self.signal_overlay_directory(basis)?;
        let page = branch.file(format!("{slot:08x}.page")).ok()?;
        request.consult().ok()?;
        let length = tree.file_length(&page).ok()?;
        if length > SIGNAL_OVERLAY_PAGE_MAXIMUM_BYTES as u64 {
            return None;
        }
        let memory = request.reserve_retained_memory(length).ok()?;
        let bytes = tree.read_bounded(&page, length).ok()?;
        Some((memory, bytes))
    }

    fn signal_overlay_directory(
        &self,
        basis: SignalOverlayBasis,
    ) -> Option<(
        ArtifactTreeMedia<'_>,
        ArtifactTreeDirectory,
        ArtifactTreeDirectory,
    )> {
        let branch = basis.branch();
        if branch.owner().home().bytes() != self.store_identity().bytes() {
            return None;
        }
        let tree = self
            .parts
            .work_runtime
            .executor
            .record_serving_media()
            .artifact_tree();
        let family = ArtifactTreeDirectory::families()
            .child("signal-overlays")
            .ok()?;
        let directory = family
            .child(&format!(
                "{:016x}-{:016x}",
                branch.owner().slot().get(),
                branch.ordinal()
            ))
            .ok()?;
        Some((tree, family, directory))
    }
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
