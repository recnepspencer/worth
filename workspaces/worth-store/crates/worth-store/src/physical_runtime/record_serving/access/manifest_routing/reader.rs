use std::sync::Arc;

use worth_store_physical_backend::ArtifactTreeFailure;
use worth_store_physical_backend::QualifiedFilesystemMedia;
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurablePhysicalRootManifest, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalRootRoutingBlock, PhysicalRootRoutingBlockView,
    PhysicalTreeIdentity, RecordArtifactFile, RootRoutingBlockScopeIdentity,
    RootRoutingCoordinateKey,
};

use crate::physical_runtime::record_serving::{
    frames::{
        frame_loading::LoadedPhysicalFrame, record_frame_reader::RecordFrameReader,
        RecordFrameAccess,
    },
    AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
};

use super::route_descent::{locate_through, RouteBlocks};
use super::ManifestDiscoveryCounterSnapshot;
mod selected_inline_route;
mod window_lookup;
use crate::physical_runtime::integrity::resident_admission::root_tree::{
    admit_resident_root_routing_block, project_borrowed_root_route, BorrowedRouteDenial,
};

pub(in crate::physical_runtime::record_serving) struct ManifestReader<'media> {
    artifacts: RecordFrameReader<'media>,
    format: AdmittedPhysicalRecordFormat,
    access: AdmittedRecordAccessPolicy,
    root: DurablePhysicalRootManifest,
    store: worth_store_physical_format::store_namespace::StableStoreIdentity,
    admission:
        crate::physical_runtime::integrity::resident_admission::load::ResidentAdmissionContext<
            'media,
        >,
    /// The routing blocks the last commit staged; a serving reader only.
    carried: Option<std::sync::Arc<crate::physical_runtime::integrity::CarriedManifestFrames>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::record_serving) enum ManifestLookupFailure {
    Backend(ArtifactTreeFailure),
    Residency(crate::physical_runtime::cache::staging::PhysicalResidencyDenial),
    Frame(crate::physical_runtime::record_serving::frames::frame_loading::FrameLoadFailureKind),
    ResidentAdmission(
        crate::physical_runtime::integrity::resident_admission::denial::ResidentIntegrityAdmissionDenial,
    ),
    Damaged,
}

impl<'media> ManifestReader<'media> {
    pub(in crate::physical_runtime::record_serving) fn with_loader(
        media: &'media QualifiedFilesystemMedia,
        loader: &'media crate::physical_runtime::record_serving::frames::frame_ports::RecordFramePorts,
        format: AdmittedPhysicalRecordFormat,
        access: AdmittedRecordAccessPolicy,
        root: &'media DurablePhysicalRootManifest,
        lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
        counters: &'media crate::physical_runtime::ResidentAdmissionCounterCells,
    ) -> Self {
        Self {
            artifacts: RecordFrameReader::bootstrap(media, loader),
            format,
            access,
            root: root.clone(),
            store: media.store_identity(),
            admission: crate::physical_runtime::integrity::resident_admission::load::ResidentAdmissionContext::new(lifecycle, counters),
            carried: None,
        }
    }

    pub(in crate::physical_runtime::record_serving) fn serving(
        residency: RecordFrameAccess,
        format: AdmittedPhysicalRecordFormat,
        access: AdmittedRecordAccessPolicy,
        root: DurablePhysicalRootManifest,
    ) -> ManifestReader<'static> {
        let admission = residency.resident_admission_context();
        let store = residency.store_identity();
        let carried = residency.carried_manifest_frames();
        ManifestReader {
            artifacts: RecordFrameReader::serving(residency),
            format,
            access,
            root,
            store,
            admission,
            carried,
        }
    }

    pub(in crate::physical_runtime::record_serving) fn locate(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        record: PersistedRecordIdentity,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Option<CurrentPhysicalRecordPlacement>, ManifestLookupFailure> {
        let mut blocks = LoadedRouteBlock {
            reader: self,
            allocation,
            current: None,
        };
        locate_through(&mut blocks, self.root.routing_root(), record, counters)
    }

    pub(in crate::physical_runtime::record_serving) fn read_block(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<PhysicalRootRoutingBlock, ManifestLookupFailure> {
        self.read_block_with_len(allocation, reference, counters)
            .map(|(block, _)| block)
    }

    pub(in crate::physical_runtime::record_serving) fn read_block_with_len(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<(PhysicalRootRoutingBlock, u64), ManifestLookupFailure> {
        self.read_shared_block_with_len(allocation, reference, counters)
            .map(|(block, len)| (Arc::unwrap_or_clone(block), len))
    }

    /// The decoded block as `read_block` returns it, shared rather than
    /// copied: a carried block is the one every read of its scope holds.
    pub(in crate::physical_runtime::record_serving) fn read_shared_block(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<Arc<PhysicalRootRoutingBlock>, ManifestLookupFailure> {
        self.read_shared_block_with_len(allocation, reference, counters)
            .map(|(block, _)| block)
    }

    fn read_shared_block_with_len(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<(Arc<PhysicalRootRoutingBlock>, u64), ManifestLookupFailure> {
        let (bytes, scope) = self.load_root_route(allocation, reference, counters)?;
        if let Some(block) = self.carried_block(&bytes, reference) {
            return Ok((block, bytes.len() as u64));
        }
        let admitted =
            admit_resident_root_routing_block(bytes.lease(), scope, self.admission.clone());
        let decoded = admitted.and_then(|admitted| {
            admitted.with_owner_decoder(self.admission.clone(), |view| {
                view.project_block(self.root.node_capacity())
            })
        });
        match decoded {
            Ok(Ok(block)) => Ok((Arc::new(block), bytes.len() as u64)),
            Ok(Err(_)) => {
                bytes.reject_projection_failure();
                Err(ManifestLookupFailure::Damaged)
            }
            Err(denial) => {
                if !denial.preserves_resident_bytes() {
                    bytes.reject_projection_failure();
                }
                Err(ManifestLookupFailure::ResidentAdmission(denial))
            }
        }
    }

    pub(in crate::physical_runtime::record_serving) fn project_borrowed<T>(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
        scratch: &mut Vec<RootRoutingCoordinateKey>,
        project: impl for<'view> FnOnce(PhysicalRootRoutingBlockView<'view>) -> T,
    ) -> Result<(T, u64), ManifestLookupFailure> {
        let (bytes, scope) = self.load_root_route(allocation, reference, counters)?;
        let decoded = project_borrowed_root_route(
            bytes.lease(),
            scope,
            self.admission.clone(),
            self.root.node_capacity(),
            scratch,
            project,
        );
        match decoded {
            Ok(result) => Ok((result, bytes.len() as u64)),
            Err(BorrowedRouteDenial::Projection) => {
                bytes.reject_projection_failure();
                Err(ManifestLookupFailure::Damaged)
            }
            Err(BorrowedRouteDenial::Integrity(denial)) => {
                if !denial.preserves_resident_bytes() {
                    bytes.reject_projection_failure();
                }
                Err(ManifestLookupFailure::ResidentAdmission(denial))
            }
            Err(BorrowedRouteDenial::Residency(denial)) => {
                Err(ManifestLookupFailure::Residency(denial))
            }
        }
    }

    /// The block the last commit staged at `reference`, when the resident
    /// frame is exactly its carried bytes under this reader's root.
    fn carried_block(
        &self,
        frame: &LoadedPhysicalFrame,
        reference: ManifestBlockReference,
    ) -> Option<Arc<PhysicalRootRoutingBlock>> {
        self.carried.as_ref()?.admit_routing_block(
            &self.admission,
            frame,
            self.root.tree_identity(),
            reference,
            self.root.node_capacity(),
        )
    }

    fn load_root_route(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<(LoadedPhysicalFrame, PhysicalArtifactScope), ManifestLookupFailure> {
        let limit = self
            .access
            .transfer_limit()
            .get()
            .min(self.format.declaration().page_size().bytes());
        let bytes = self
            .artifacts
            .load_bounded(
                allocation,
                RecordArtifactFile::RootRoutingBlock {
                    generation: reference.generation(),
                    block: reference.block(),
                },
                limit,
            )
            .map_err(|failure| {
                counters.observe_failed_work(failure.work_trace());
                match failure.kind() {
                    crate::physical_runtime::record_serving::frames::frame_loading::FrameLoadFailureKind::Backend(reason) => ManifestLookupFailure::Backend(reason),
                    crate::physical_runtime::record_serving::frames::frame_loading::FrameLoadFailureKind::Residency(reason) => ManifestLookupFailure::Residency(reason),
                    kind => ManifestLookupFailure::Frame(kind),
                }
            })?;
        counters.observe_block(bytes.len(), bytes.work_trace());
        let Some(tree) = PhysicalTreeIdentity::new(self.root.tree_identity()) else {
            bytes.reject_projection_failure();
            return Err(ManifestLookupFailure::Damaged);
        };
        let Ok(range) = PhysicalByteRange::new(0, bytes.len() as u64) else {
            bytes.reject_projection_failure();
            return Err(ManifestLookupFailure::Damaged);
        };
        let scope = PhysicalArtifactScope::root_routing_block(
            self.store,
            self.format.declaration(),
            RootRoutingBlockScopeIdentity::new(tree, reference),
            range,
        );
        Ok((bytes, scope))
    }

    pub(in crate::physical_runtime::record_serving) const fn format_declaration(
        &self,
    ) -> worth_store_physical_format::PhysicalRecordFormatDeclaration {
        self.format.declaration()
    }

    /// Generation of the root this reader routes through: the committed root
    /// a commit plans against.
    pub(in crate::physical_runtime::record_serving) const fn root_generation(&self) -> u64 {
        self.root.generation()
    }
}

/// Each level loaded through the reader, held only while the descent reads it.
struct LoadedRouteBlock<'reader, 'media> {
    reader: &'reader ManifestReader<'media>,
    allocation: &'reader crate::physical_runtime::cache::staging::OperationAllocationGrant,
    current: Option<Arc<PhysicalRootRoutingBlock>>,
}

impl RouteBlocks for LoadedRouteBlock<'_, '_> {
    type Failure = ManifestLookupFailure;

    fn block(
        &mut self,
        _depth: usize,
        reference: ManifestBlockReference,
        counters: &mut ManifestDiscoveryCounterSnapshot,
    ) -> Result<&PhysicalRootRoutingBlock, ManifestLookupFailure> {
        let block = self
            .reader
            .read_shared_block(self.allocation, reference, counters)?;
        Ok(self.current.insert(block))
    }
}
