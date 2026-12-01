mod execution;
use worth_store_physical_format::{
    BlobRecordKind, DurableExtentRecordPlacement, DurableInlineRecordPlacement,
    SelectedRecordContentClass,
};

mod directory_basis;
mod released_control;
mod released_directory_basis;
mod released_head_basis;
mod resource_shape;
mod reuse_basis;
pub(in crate::physical_runtime) use directory_basis::PreparedDerivedDirectoryBasis;
pub(in crate::physical_runtime) use released_directory_basis::PreparedReleasedDirectoryRebinding;
pub(in crate::physical_runtime) use released_head_basis::{
    PreparedReleaseHeadBasis, PreparedReleasedDropBasis,
};
pub use resource_shape::PhysicalMutationResourceShape;
pub(in crate::physical_runtime) use reuse_basis::PreparedReuseDeclarationBasis;

use crate::physical_runtime::{
    durability::{AdmittedPhysicalMutation, PreparedPhysicalDataPlan},
    AdmittedRecordPlacementPolicy, PhysicalGroupQueueAdmissionTick, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyKeyIdentity, PhysicalMutationIdempotencyLease,
    PhysicalMutationIdentity, PhysicalMutationRequestFingerprint, PhysicalSignalProfileIdentity,
    PhysicalWorkSemanticBasis, PreparedPhysicalRootProjection, RecordAppendBatch,
};

use super::CanonicalPayloadMaterializationObservation;
mod extent_copy;
mod sealed_repack;
pub(in crate::physical_runtime) use sealed_repack::SealedGeneration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalMutationAdmissionDisposition {
    Fresh,
    DuplicateUnresolved,
}

/// The exact current placement a record-preserving rewrite was prepared from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PreparedRewriteAnchor {
    Inline(DurableInlineRecordPlacement),
    Extent(DurableExtentRecordPlacement),
    ExtentCopy(DurableExtentRecordPlacement),
    SealedRepack(sealed_repack::SealedGeneration),
}

pub struct PreparedPhysicalMutation {
    admission: AdmittedPhysicalMutation,
    data: Box<PreparedPhysicalMutationData>,
    data_planned: bool,
    placement: AdmittedRecordPlacementPolicy,
    manifest_capacity_transition: super::PhysicalManifestCapacityTransition,
    deadline: PhysicalMutationDeadline,
    group_queue_admission: PhysicalGroupQueueAdmissionTick,
    signal_profile: PhysicalSignalProfileIdentity,
    durability_policy_basis: PhysicalWorkSemanticBasis,
    resources: PhysicalMutationResourceShape,
    start: crate::physical_runtime::PhysicalMutationStartPort,
    selected_segment_rewrite: bool,
    rewrite_pages: u32,
    source_root_generation: u64,
    rewrite_anchor: Option<PreparedRewriteAnchor>,
    blob_record_kind: Option<BlobRecordKind>,
    selected_content_class: SelectedRecordContentClass,
    inline_only: bool,
    derived_directory_basis: Option<PreparedDerivedDirectoryBasis>,
    released_drop_basis: Option<PreparedReleasedDropBasis>,
    released_directory_record: bool,
    released_control_placement:
        Option<crate::physical_runtime::record_serving::arena::ReleasedControlArenaPlacement>,
    reuse_declaration_basis: Option<PreparedReuseDeclarationBasis>,
}

pub(in crate::physical_runtime) struct PreparedPhysicalMutationContext {
    pub(in crate::physical_runtime) placement: AdmittedRecordPlacementPolicy,
    pub(in crate::physical_runtime) manifest_capacity_transition:
        super::PhysicalManifestCapacityTransition,
    pub(in crate::physical_runtime) deadline: PhysicalMutationDeadline,
    pub(in crate::physical_runtime) group_queue_admission: PhysicalGroupQueueAdmissionTick,
    pub(in crate::physical_runtime) signal_profile: PhysicalSignalProfileIdentity,
    pub(in crate::physical_runtime) durability_policy_basis: PhysicalWorkSemanticBasis,
    pub(in crate::physical_runtime) resources: PhysicalMutationResourceShape,
    pub(in crate::physical_runtime) start: crate::physical_runtime::PhysicalMutationStartPort,
    pub(in crate::physical_runtime) selected_segment_rewrite: bool,
    pub(in crate::physical_runtime) rewrite_pages: u32,
    pub(in crate::physical_runtime) source_root_generation: u64,
    pub(in crate::physical_runtime) rewrite_anchor: Option<PreparedRewriteAnchor>,
    pub(in crate::physical_runtime) blob_record_kind: Option<BlobRecordKind>,
    pub(in crate::physical_runtime) selected_content_class: SelectedRecordContentClass,
    pub(in crate::physical_runtime) inline_only: bool,
    pub(in crate::physical_runtime) derived_directory_basis: Option<PreparedDerivedDirectoryBasis>,
    pub(in crate::physical_runtime) reuse_declaration_basis: Option<PreparedReuseDeclarationBasis>,
}

pub(in crate::physical_runtime) struct PlannedPhysicalMutationParts {
    pub(in crate::physical_runtime) admission: AdmittedPhysicalMutation,
    pub(in crate::physical_runtime) batch: RecordAppendBatch,
    pub(in crate::physical_runtime) data: PreparedPhysicalDataPlan,
    pub(in crate::physical_runtime) root: PreparedPhysicalRootProjection,
    pub(in crate::physical_runtime) context: PreparedPhysicalMutationContext,
}

enum PreparedPhysicalMutationData {
    Unplanned {
        batch: RecordAppendBatch,
        materialization: CanonicalPayloadMaterializationObservation,
        copy: Option<crate::physical_runtime::record_serving::CompletedExtentCopy>,
    },
    Planned {
        batch: RecordAppendBatch,
        data: PreparedPhysicalDataPlan,
        root: PreparedPhysicalRootProjection,
    },
}

impl PreparedPhysicalMutation {
    pub(in crate::physical_runtime::record_serving) fn new(
        admission: AdmittedPhysicalMutation,
        batch: RecordAppendBatch,
        materialization: CanonicalPayloadMaterializationObservation,
        context: PreparedPhysicalMutationContext,
    ) -> Self {
        Self {
            admission,
            data: Box::new(PreparedPhysicalMutationData::Unplanned {
                batch,
                materialization,
                copy: None,
            }),
            data_planned: false,
            placement: context.placement,
            manifest_capacity_transition: context.manifest_capacity_transition,
            deadline: context.deadline,
            group_queue_admission: context.group_queue_admission,
            signal_profile: context.signal_profile,
            durability_policy_basis: context.durability_policy_basis,
            resources: context.resources,
            start: context.start,
            selected_segment_rewrite: context.selected_segment_rewrite,
            rewrite_pages: context.rewrite_pages,
            source_root_generation: context.source_root_generation,
            rewrite_anchor: context.rewrite_anchor,
            blob_record_kind: context.blob_record_kind,
            selected_content_class: context.selected_content_class,
            inline_only: context.inline_only,
            derived_directory_basis: context.derived_directory_basis,
            released_drop_basis: None,
            released_directory_record: false,
            released_control_placement: None,
            reuse_declaration_basis: context.reuse_declaration_basis,
        }
    }

    pub(in crate::physical_runtime::record_serving) fn mark_selected_segment_rewrite(
        mut self,
        source_root_generation: u64,
        pages: u32,
        anchor: Option<DurableInlineRecordPlacement>,
    ) -> Self {
        self.selected_segment_rewrite = true;
        self.rewrite_pages = pages;
        self.source_root_generation = source_root_generation;
        self.rewrite_anchor = anchor.map(PreparedRewriteAnchor::Inline);
        self
    }

    /// Marks a copy-on-write of one current extent generation.
    pub(in crate::physical_runtime::record_serving) fn mark_extent_record_rewrite(
        mut self,
        source_root_generation: u64,
        source: DurableExtentRecordPlacement,
    ) -> Self {
        self.selected_segment_rewrite = true;
        self.rewrite_pages = 1;
        self.source_root_generation = source_root_generation;
        self.rewrite_anchor = Some(PreparedRewriteAnchor::Extent(source));
        self
    }

    pub(in crate::physical_runtime) const fn rewrite_anchor(
        &self,
    ) -> Option<DurableInlineRecordPlacement> {
        match self.rewrite_anchor {
            Some(PreparedRewriteAnchor::Inline(anchor)) => Some(anchor),
            _ => None,
        }
    }

    pub(in crate::physical_runtime) const fn extent_rewrite_source(
        &self,
    ) -> Option<DurableExtentRecordPlacement> {
        match self.rewrite_anchor {
            Some(PreparedRewriteAnchor::Extent(source)) => Some(source),
            _ => None,
        }
    }

    pub(in crate::physical_runtime) const fn rewrite_pages(&self) -> u32 {
        self.rewrite_pages
    }

    pub(in crate::physical_runtime) const fn selected_segment_rewrite(&self) -> bool {
        self.selected_segment_rewrite
    }

    pub(in crate::physical_runtime) const fn source_root_generation(&self) -> u64 {
        self.source_root_generation
    }

    pub const fn mutation_identity(&self) -> PhysicalMutationIdentity {
        self.admission.mutation_identity()
    }

    pub const fn idempotency_identity(&self) -> PhysicalMutationIdempotencyKeyIdentity {
        self.admission.idempotency_identity()
    }

    pub const fn idempotency_lease(&self) -> PhysicalMutationIdempotencyLease {
        self.admission.lease()
    }

    pub const fn request_fingerprint(&self) -> PhysicalMutationRequestFingerprint {
        self.admission.fingerprint()
    }

    pub const fn deadline(&self) -> PhysicalMutationDeadline {
        self.deadline
    }

    pub const fn group_queue_admission_tick(&self) -> PhysicalGroupQueueAdmissionTick {
        self.group_queue_admission
    }

    pub const fn signal_profile(&self) -> PhysicalSignalProfileIdentity {
        self.signal_profile
    }

    pub(in crate::physical_runtime) const fn placement(&self) -> AdmittedRecordPlacementPolicy {
        self.placement
    }

    pub(in crate::physical_runtime) const fn blob_record_kind(&self) -> Option<BlobRecordKind> {
        self.blob_record_kind
    }

    pub(in crate::physical_runtime) const fn selected_content_class(
        &self,
    ) -> SelectedRecordContentClass {
        self.selected_content_class
    }

    pub(in crate::physical_runtime) const fn inline_only(&self) -> bool {
        self.inline_only
    }
    pub(in crate::physical_runtime) const fn reuse_declaration_basis(
        &self,
    ) -> Option<PreparedReuseDeclarationBasis> {
        self.reuse_declaration_basis
    }
    pub(in crate::physical_runtime) const fn manifest_capacity_transition(
        &self,
    ) -> super::PhysicalManifestCapacityTransition {
        self.manifest_capacity_transition
    }
    pub fn durability_policy_basis(&self) -> PhysicalWorkSemanticBasis {
        self.durability_policy_basis.clone()
    }
    pub const fn resources(&self) -> PhysicalMutationResourceShape {
        self.resources
    }
    pub(in crate::physical_runtime) fn planned_frame_count_and_bytes(&self) -> Option<(u64, u64)> {
        match self.data.as_ref() {
            PreparedPhysicalMutationData::Planned { data, .. } => {
                Some(data.frame_count_and_bytes())
            }
            PreparedPhysicalMutationData::Unplanned { .. } => None,
        }
    }

    pub const fn disposition(&self) -> PhysicalMutationAdmissionDisposition {
        if self.admission.is_fresh() {
            PhysicalMutationAdmissionDisposition::Fresh
        } else {
            PhysicalMutationAdmissionDisposition::DuplicateUnresolved
        }
    }

    pub(in crate::physical_runtime) const fn data_is_planned(&self) -> bool {
        self.data_planned
    }

    pub(in crate::physical_runtime) fn duplicate_prepared_batch(&self) -> RecordAppendBatch {
        match self.data.as_ref() {
            PreparedPhysicalMutationData::Unplanned { batch, .. }
            | PreparedPhysicalMutationData::Planned { batch, .. } => batch.duplicate_prepared(),
        }
    }

    pub(in crate::physical_runtime::record_serving) fn materialization_observation(
        &self,
    ) -> CanonicalPayloadMaterializationObservation {
        match self.data.as_ref() {
            PreparedPhysicalMutationData::Unplanned {
                materialization, ..
            } => *materialization,
            PreparedPhysicalMutationData::Planned { .. } => {
                unreachable!("materialization observation is consumed during data planning")
            }
        }
    }

    pub(in crate::physical_runtime::record_serving) fn attach_plans(
        mut self,
        data: PreparedPhysicalDataPlan,
        root: PreparedPhysicalRootProjection,
    ) -> Self {
        let batch = match *self.data {
            PreparedPhysicalMutationData::Unplanned { batch, .. } => batch,
            PreparedPhysicalMutationData::Planned { .. } => {
                unreachable!("a prepared mutation receives one immutable data plan")
            }
        };
        self.data = Box::new(PreparedPhysicalMutationData::Planned { batch, data, root });
        self.data_planned = true;
        self
    }

    pub(in crate::physical_runtime) fn into_parts(self) -> PlannedPhysicalMutationParts {
        assert!(
            self.released_control_placement.is_none(),
            "a planned root owns its released-control arena claim"
        );
        let PreparedPhysicalMutationData::Planned { batch, data, root } = *self.data else {
            unreachable!("fresh WAL reservation requires the director-attached data plan")
        };
        PlannedPhysicalMutationParts {
            admission: self.admission,
            batch,
            data,
            root,
            context: PreparedPhysicalMutationContext {
                placement: self.placement,
                manifest_capacity_transition: self.manifest_capacity_transition,
                deadline: self.deadline,
                group_queue_admission: self.group_queue_admission,
                signal_profile: self.signal_profile,
                durability_policy_basis: self.durability_policy_basis,
                resources: self.resources,
                start: self.start,
                selected_segment_rewrite: self.selected_segment_rewrite,
                rewrite_pages: self.rewrite_pages,
                source_root_generation: self.source_root_generation,
                rewrite_anchor: self.rewrite_anchor,
                blob_record_kind: self.blob_record_kind,
                selected_content_class: self.selected_content_class,
                inline_only: self.inline_only,
                derived_directory_basis: self.derived_directory_basis,
                reuse_declaration_basis: self.reuse_declaration_basis,
            },
        }
    }

    pub(in crate::physical_runtime) fn from_planned_parts(
        parts: PlannedPhysicalMutationParts,
    ) -> Self {
        Self {
            admission: parts.admission,
            data: Box::new(PreparedPhysicalMutationData::Planned {
                batch: parts.batch,
                data: parts.data,
                root: parts.root,
            }),
            data_planned: true,
            placement: parts.context.placement,
            manifest_capacity_transition: parts.context.manifest_capacity_transition,
            deadline: parts.context.deadline,
            group_queue_admission: parts.context.group_queue_admission,
            signal_profile: parts.context.signal_profile,
            durability_policy_basis: parts.context.durability_policy_basis,
            resources: parts.context.resources,
            start: parts.context.start,
            selected_segment_rewrite: parts.context.selected_segment_rewrite,
            rewrite_pages: parts.context.rewrite_pages,
            source_root_generation: parts.context.source_root_generation,
            rewrite_anchor: parts.context.rewrite_anchor,
            blob_record_kind: parts.context.blob_record_kind,
            selected_content_class: parts.context.selected_content_class,
            inline_only: parts.context.inline_only,
            derived_directory_basis: parts.context.derived_directory_basis,
            reuse_declaration_basis: parts.context.reuse_declaration_basis,
            // The immutable planned root now owns the exact WAL head effect.
            // This derivation basis is only needed before data planning.
            released_drop_basis: None,
            released_directory_record: false,
            released_control_placement: None,
        }
    }
}
