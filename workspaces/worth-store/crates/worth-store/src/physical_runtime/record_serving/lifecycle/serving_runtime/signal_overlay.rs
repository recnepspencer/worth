//! Confined optional overlay pages, outside the authoritative Store journals.
//!
//! The Store owns only the page address and its bounded bytes. Page framing,
//! checksums and the exact basis check belong to the caller's codec.
use super::ServingPhysicalRuntime;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductBranchIncarnation;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_store_physical_backend::{
    ArtifactTreeDirectory, ArtifactTreeFailureKind, ArtifactTreeMedia,
};

/// The branch head and schema shared by every page under one overlay root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolatileOverlayHead {
    branch: DurableProductBranchIncarnation,
    head_commit_ordinal: u64,
    schema_digest: [u8; 32],
}

impl VolatileOverlayHead {
    pub const fn new(
        branch: DurableProductBranchIncarnation,
        head_commit_ordinal: u64,
        schema_digest: [u8; 32],
    ) -> Self {
        Self {
            branch,
            head_commit_ordinal,
            schema_digest,
        }
    }

    pub const fn branch(self) -> DurableProductBranchIncarnation {
        self.branch
    }

    pub const fn head_commit_ordinal(self) -> u64 {
        self.head_commit_ordinal
    }

    pub const fn schema_digest(self) -> [u8; 32] {
        self.schema_digest
    }
}

/// A single page leaf: one disclosure scope and slot under an overlay head.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolatileOverlayPageKey {
    head: VolatileOverlayHead,
    scope_digest: [u8; 32],
    slot: u32,
}

impl VolatileOverlayPageKey {
    pub const fn new(head: VolatileOverlayHead, scope_digest: [u8; 32], slot: u32) -> Self {
        Self {
            head,
            scope_digest,
            slot,
        }
    }

    pub const fn head(self) -> VolatileOverlayHead {
        self.head
    }

    pub const fn scope_digest(self) -> [u8; 32] {
        self.scope_digest
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    fn leaf_name(self, extension: &str) -> String {
        let scope = CanonicalDigestId::new(self.scope_digest).render_hex();
        format!("{scope}-{:08x}.{extension}", self.slot)
    }
}

struct OverlayTree<'a> {
    media: ArtifactTreeMedia<'a>,
    family: ArtifactTreeDirectory,
    branch: ArtifactTreeDirectory,
    head: ArtifactTreeDirectory,
}

impl ServingPhysicalRuntime {
    /// Offer at most `max_bytes` of a page to the caller's codec. Unavailable
    /// or oversized bytes are a cache miss; the codec must readmit the bytes
    /// against the exact authoritative read basis it retains.
    pub fn inspect_signal_overlay_page<R>(
        &self,
        key: VolatileOverlayPageKey,
        max_bytes: u64,
        request: &ExecutionRequest<'_, '_>,
        inspect: impl FnOnce(&[u8]) -> Option<R>,
    ) -> Option<R> {
        let _operation = self.fence.enter_op().ok()?;
        let (_memory, bytes) = self.read_signal_overlay_page(key, max_bytes, request)?;
        inspect(&bytes)
    }

    /// Replace a single leaf. Interrupted publication can drop the cache;
    /// neither the authoritative root nor its sequence changes here. The
    /// owner checks branch residency under the same lock used by reclamation.
    pub fn persist_signal_overlay_page(
        &self,
        key: VolatileOverlayPageKey,
        request: &ExecutionRequest<'_, '_>,
        bytes: &[u8],
        branch_is_retained: impl FnOnce() -> bool,
    ) -> Option<()> {
        request.consult().ok()?;
        let _operation = self.fence.enter_op().ok()?;
        let _publication = self.claim_signal_overlay_publication()?;
        if !branch_is_retained() {
            return None;
        }
        let OverlayTree {
            media,
            family,
            branch,
            head,
        } = self.signal_overlay_tree(key.head)?;
        let page = head.file(key.leaf_name("page")).ok()?;
        prepare_directory(&media, &ArtifactTreeDirectory::families(), &family)?;
        prepare_directory(&media, &family, &branch)?;
        prepare_directory(&media, &branch, &head)?;

        let temporary = head.file(key.leaf_name("pending")).ok()?;
        // Reuse the same confined staging name. A completed replacement and
        // a torn staging write both leave an independently valid leaf or miss.
        if media.file_exists(&temporary).ok()? {
            media.remove_file_durably(&temporary).ok()?;
        }
        media.write_new(&temporary, bytes).ok()?;
        media.synchronize_file(&temporary).ok()?;
        request.consult().ok()?;
        media.replace(&temporary, &page).ok()?;
        media.synchronize_directory(&head).ok()
    }

    fn read_signal_overlay_page(
        &self,
        key: VolatileOverlayPageKey,
        max_bytes: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Option<(Option<worth_execution::ExecutionMemoryReservation>, Vec<u8>)> {
        let OverlayTree { media, head, .. } = self.signal_overlay_tree(key.head)?;
        let page = head.file(key.leaf_name("page")).ok()?;
        request.consult().ok()?;
        let length = media.file_length(&page).ok()?;
        if length > max_bytes {
            return None;
        }
        let memory = request.reserve_retained_memory(length).ok()?;
        let bytes = media.read_bounded(&page, length).ok()?;
        Some((memory, bytes))
    }

    fn signal_overlay_tree(&self, overlay: VolatileOverlayHead) -> Option<OverlayTree<'_>> {
        let branch = overlay.branch;
        if branch.owner().home().bytes() != self.store_identity().bytes() {
            return None;
        }
        let media = self.signal_overlay_media();
        let family = signal_overlay_family()?;
        let branch = signal_overlay_branch(&family, branch)?;
        // A fork can still read its captured predecessor after the base head
        // moves. Other versions of the same slot have different roots.
        let head = signal_overlay_head(&branch, overlay)?;
        Some(OverlayTree {
            media,
            family,
            branch,
            head,
        })
    }

    pub(super) fn signal_overlay_media(&self) -> ArtifactTreeMedia<'_> {
        self.media.artifact_tree()
    }
}

pub(super) struct SignalOverlayPublication<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for SignalOverlayPublication<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl ServingPhysicalRuntime {
    pub(super) fn claim_signal_overlay_publication(&self) -> Option<SignalOverlayPublication<'_>> {
        use std::sync::atomic::Ordering::{Acquire, Relaxed};
        let claimed = &self.signal_overlay_publication;
        claimed
            .compare_exchange(false, true, Acquire, Relaxed)
            .ok()?;
        Some(SignalOverlayPublication(claimed))
    }
}

pub(super) fn signal_overlay_family() -> Option<ArtifactTreeDirectory> {
    ArtifactTreeDirectory::families()
        .child("signal-overlays")
        .ok()
}

pub(super) fn signal_overlay_branch(
    family: &ArtifactTreeDirectory,
    branch: DurableProductBranchIncarnation,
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
    overlay: VolatileOverlayHead,
) -> Option<ArtifactTreeDirectory> {
    branch
        .child(&format!(
            "{:016x}-{}",
            overlay.head_commit_ordinal,
            CanonicalDigestId::new(overlay.schema_digest).render_hex(),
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
