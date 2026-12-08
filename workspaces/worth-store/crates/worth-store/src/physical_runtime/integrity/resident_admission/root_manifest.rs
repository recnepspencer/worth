use super::frame_image::ResidentFrameImage;
use worth_store_physical_format::integrity::{
    validate_root_manifest, IntegrityValidatedRootManifest, PhysicalArtifactScope,
    PhysicalByteRange, RootManifestIntegrityValidation, UntrustedPhysicalArtifact,
};
use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, DurablePhysicalRootManifest,
    PhysicalRecordFormatDeclaration, RecordArtifactFile,
};

use super::{
    denial::ResidentIntegrityAdmissionDenial, load::ResidentAdmissionContext,
    record_binding::ResidentIntegrityRecordBinding,
};
use crate::physical_runtime::RootProtocolAdmissionDenial;

pub(in crate::physical_runtime) struct IntegrityAdmittedResidentRootManifest<'frame> {
    source: ResidentIntegrityRecordBinding<'frame>,
    projection: Option<AdmittedRootManifestProjection>,
}

#[cfg(test)]
pub(in crate::physical_runtime) fn admit_resident_root_manifest<'frame>(
    lease: &'frame dyn ResidentFrameImage,
    scope: PhysicalArtifactScope,
    context: ResidentAdmissionContext<'_>,
) -> Result<IntegrityAdmittedResidentRootManifest<'frame>, ResidentIntegrityAdmissionDenial> {
    if let Some(source) = context.reuse(lease, scope)? {
        return Ok(IntegrityAdmittedResidentRootManifest {
            source,
            projection: None,
        });
    }
    let input = context.exact_input(lease, scope)?;
    context.observe_fresh_validation();
    match validate_root_manifest(input, scope).0 {
        RootManifestIntegrityValidation::Intact(validated) => {
            if !validated.matches_input(input) {
                return context.deny(ResidentIntegrityAdmissionDenial::SourceIncarnationMismatch);
            }
            let projection = AdmittedRootManifestProjection::from_validated(&validated);
            let source =
                context.bind_validated(lease, scope, validated.into_validation_record())?;
            Ok(IntegrityAdmittedResidentRootManifest {
                source,
                projection: Some(projection),
            })
        }
        RootManifestIntegrityValidation::Rejected(rejection) => {
            context.validation_rejected(rejection)
        }
    }
}

#[cfg(test)]
pub(in crate::physical_runtime) struct IntegrityAdmittedResidentRootManifestView<'frame> {
    lease: &'frame dyn ResidentFrameImage,
    scope: PhysicalArtifactScope,
}

struct BoundResidentRootManifestSource<'frame> {
    lease: &'frame dyn ResidentFrameImage,
    scope: PhysicalArtifactScope,
}

#[derive(Clone, Copy)]
struct AdmittedRootManifestProjection {
    generation: u64,
    tree_identity: u64,
    node_capacity: u16,
    free_space_checksum: u32,
    record_count: u64,
    next_block: u64,
    next_segment_block: u64,
    routing_root: Option<worth_store_physical_format::ManifestBlockReference>,
    segment_root: Option<worth_store_physical_format::SegmentManifestBlockReference>,
    free_space_root: Option<worth_store_physical_format::FreeSpaceBlockReference>,
    release_custody_head_root:
        Option<worth_store_physical_format::ReleaseCustodyHeadBlockReferenceV1>,
    next_release_custody_head_block: u64,
    latest_blob_publication: Option<worth_store_physical_format::IndexedThroughBlobPublication>,
    latest_blob_quarantine: Option<worth_store_physical_format::PersistedRecordIdentity>,
    tier_epoch_anchor: Option<[u8; 32]>,
    record_anchors: worth_store_physical_format::RecordAnchorTable,
    derived_family_directory:
        Option<worth_store_physical_format::DerivedFamilyRootDirectoryBinding>,
    last_inline_record: Option<worth_store_physical_format::PersistedRecordIdentity>,
    last_inline_segment: Option<worth_store_physical_format::SegmentGenerationCell>,
    requires_maintenance_protocol: bool,
}

pub(in crate::physical_runtime) fn admit_loaded_root_manifest<'frame>(
    lease: &'frame dyn ResidentFrameImage,
    lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    store: StableStoreIdentity,
    format: PhysicalRecordFormatDeclaration,
    generation: u64,
    counters: &crate::physical_runtime::ResidentAdmissionCounterCells,
) -> Result<IntegrityAdmittedResidentRootManifest<'frame>, RootProtocolAdmissionDenial> {
    let context = ResidentAdmissionContext::new(lifecycle, counters);
    let source = match BoundResidentRootManifestSource::bind(lease, store, format, generation) {
        Ok(source) => source,
        Err(denial) => {
            counters.observe_refusal_before_owner_entry();
            return Err(denial);
        }
    };
    // The existing bootstrap consumer needs a parsed projection. Its cutover is
    // deliberately separate from the retained-record decoder seam above.
    let input = context
        .exact_input(lease, source.scope)
        .map_err(map_resident_denial)?;
    context.observe_fresh_validation();
    let validated = match validate_root_manifest(input, source.scope).0 {
        RootManifestIntegrityValidation::Intact(validated) => validated,
        RootManifestIntegrityValidation::Rejected(rejection) => {
            context
                .validation_rejected::<()>(rejection)
                .expect_err("rejected validation records a denial");
            return Err(RootProtocolAdmissionDenial::from_validation(rejection));
        }
    };
    source.admit(input, validated, context)
}

/// Admits a historical root through the same integrity boundary as bootstrap.
pub(in crate::physical_runtime) fn project_loaded_root_manifest(
    lease: &dyn ResidentFrameImage,
    store: StableStoreIdentity,
    format: PhysicalRecordFormatDeclaration,
    generation: u64,
    context: ResidentAdmissionContext<'_>,
) -> Result<DurablePhysicalRootManifest, RootProtocolAdmissionDenial> {
    let source = BoundResidentRootManifestSource::bind(lease, store, format, generation)?;
    let input = context
        .exact_input(lease, source.scope)
        .map_err(map_resident_denial)?;
    context.observe_fresh_validation();
    let validated = match validate_root_manifest(input, source.scope).0 {
        RootManifestIntegrityValidation::Intact(validated) => validated,
        RootManifestIntegrityValidation::Rejected(rejection) => {
            let _ = context.validation_rejected::<()>(rejection);
            return Err(RootProtocolAdmissionDenial::from_validation(rejection));
        }
    };
    let admitted = source.admit(input, validated, context.clone())?;
    let projection = admitted
        .projection
        .ok_or(RootProtocolAdmissionDenial::OwnerProjectionRejected)?;
    context
        .with_owner_decoder(admitted.source, |_, _| projection.project())
        .map_err(map_resident_denial)?
}

impl<'frame> BoundResidentRootManifestSource<'frame> {
    fn bind(
        lease: &'frame dyn ResidentFrameImage,
        store: StableStoreIdentity,
        format: PhysicalRecordFormatDeclaration,
        generation: u64,
    ) -> Result<Self, RootProtocolAdmissionDenial> {
        let coordinate = lease.key().coordinate();
        let expected = RecordArtifactFile::RootManifest { generation };
        if coordinate.artifact() != expected || lease.key().store() != store {
            return Err(RootProtocolAdmissionDenial::SourceArtifactMismatch);
        }
        let range = PhysicalByteRange::new(coordinate.offset(), u64::from(coordinate.length()))
            .map_err(|_| RootProtocolAdmissionDenial::SourceRangeMismatch)?;
        let scope = PhysicalArtifactScope::root_manifest(store, format, generation, range)
            .map_err(|_| RootProtocolAdmissionDenial::SourceArtifactMismatch)?;
        Ok(Self { lease, scope })
    }

    fn admit(
        self,
        input: UntrustedPhysicalArtifact<'frame>,
        validated: IntegrityValidatedRootManifest<'frame>,
        context: ResidentAdmissionContext<'_>,
    ) -> Result<IntegrityAdmittedResidentRootManifest<'frame>, RootProtocolAdmissionDenial> {
        if !validated.matches_input(input) {
            let _refusal =
                context.refuse_source(ResidentIntegrityAdmissionDenial::SourceIncarnationMismatch);
            return Err(RootProtocolAdmissionDenial::SourceIncarnationMismatch);
        }
        let projection = AdmittedRootManifestProjection::from_validated(&validated);
        let source = context
            .bind_validated(self.lease, self.scope, validated.into_validation_record())
            .map_err(map_resident_denial)?;
        Ok(IntegrityAdmittedResidentRootManifest {
            source,
            projection: Some(projection),
        })
    }
}

impl<'frame> IntegrityAdmittedResidentRootManifest<'frame> {
    #[cfg(test)]
    pub(in crate::physical_runtime) fn with_owner_decoder<T>(
        self,
        current_lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
        counters: &crate::physical_runtime::ResidentAdmissionCounterCells,
        decoder: impl for<'view> FnOnce(IntegrityAdmittedResidentRootManifestView<'view>) -> T,
    ) -> Result<T, RootProtocolAdmissionDenial> {
        let context = ResidentAdmissionContext::new(current_lifecycle, counters);
        context
            .with_owner_decoder(self.source, |lease, scope| {
                decoder(IntegrityAdmittedResidentRootManifestView { lease, scope })
            })
            .map_err(map_resident_denial)
    }

    pub(in crate::physical_runtime) fn project(
        self,
        current_lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
        counters: &crate::physical_runtime::ResidentAdmissionCounterCells,
    ) -> Result<DurablePhysicalRootManifest, RootProtocolAdmissionDenial> {
        let projection = self
            .projection
            .ok_or(RootProtocolAdmissionDenial::OwnerProjectionRejected)?;
        let context = ResidentAdmissionContext::new(current_lifecycle, counters);
        context
            .with_owner_decoder(self.source, |_, _| projection.project())
            .map_err(map_resident_denial)?
    }
}

#[cfg(test)]
impl IntegrityAdmittedResidentRootManifestView<'_> {
    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        self.lease
    }

    pub(in crate::physical_runtime) const fn scope(&self) -> PhysicalArtifactScope {
        self.scope
    }
}

fn map_resident_denial(_: ResidentIntegrityAdmissionDenial) -> RootProtocolAdmissionDenial {
    RootProtocolAdmissionDenial::ResidentFrame
}

impl AdmittedRootManifestProjection {
    fn from_validated(validated: &IntegrityValidatedRootManifest<'_>) -> Self {
        Self {
            generation: validated.root_generation(),
            tree_identity: validated.tree_identity(),
            node_capacity: validated.node_capacity(),
            free_space_checksum: validated.free_space_checksum(),
            record_count: validated.record_count(),
            next_block: validated.next_block(),
            next_segment_block: validated.next_segment_block(),
            routing_root: validated.routing_root(),
            segment_root: validated.segment_root(),
            free_space_root: validated.free_space_root(),
            release_custody_head_root: validated.release_custody_head_root(),
            next_release_custody_head_block: validated.next_release_custody_head_block(),
            latest_blob_publication: validated.latest_blob_publication(),
            latest_blob_quarantine: validated.latest_blob_quarantine(),
            tier_epoch_anchor: validated.tier_epoch_anchor(),
            record_anchors: validated.record_anchors(),
            derived_family_directory: validated.derived_family_directory(),
            last_inline_record: validated.last_inline_record(),
            last_inline_segment: validated.last_inline_segment(),
            requires_maintenance_protocol: validated.requires_maintenance_protocol(),
        }
    }

    fn project(self) -> Result<DurablePhysicalRootManifest, RootProtocolAdmissionDenial> {
        let admitted = DurablePhysicalRootManifest::builder(
            self.generation,
            self.tree_identity,
            self.node_capacity,
            self.free_space_checksum,
        )
        .record_count(self.record_count)
        .next_block(self.next_block)
        .next_segment_block(self.next_segment_block)
        .routing_root(self.routing_root)
        .segment_root(self.segment_root)
        .free_space_root(self.free_space_root)
        .release_custody_head_root(self.release_custody_head_root)
        .next_release_custody_head_block(self.next_release_custody_head_block)
        .latest_blob_publication(self.latest_blob_publication)
        .latest_blob_quarantine(self.latest_blob_quarantine)
        .tier_epoch_anchor(self.tier_epoch_anchor)
        .record_anchors(self.record_anchors)
        .derived_family_directory(self.derived_family_directory)
        .last_inline_record(self.last_inline_record)
        .last_inline_segment(self.last_inline_segment)
        .admit()
        .ok_or(RootProtocolAdmissionDenial::OwnerProjectionRejected)?;
        Ok(if self.requires_maintenance_protocol {
            admitted.with_maintenance_protocol()
        } else {
            admitted
        })
    }
}
