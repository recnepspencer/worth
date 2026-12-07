use super::super::super::durable_preparation::CanonicalPayloadMaterializationObservation;
use super::super::durable_preparation::{map_record_denial, PhysicalMutationPreparationAdmission};
use super::super::selected_segment_rewrite::admitted_terminal;
use super::super::RecordPublicationDirector;
use crate::physical_runtime::durability::PhysicalMutationOperationFamily;
use crate::physical_runtime::record_serving::{
    RecordAppendBatch, RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    PhysicalMutationPreparationOutcome, PhysicalMutationPreparationSuccess,
    PhysicalMutationRequest, PhysicalMutationResourceShape, PreparedPhysicalMutation,
    PreparedPhysicalMutationContext,
};
use worth_proof::TransitionOutcome;

impl RecordPublicationDirector {
    pub(in crate::physical_runtime::record_serving::publication::director) fn rewrite_source_changed(
        &self,
        prepared: &PreparedPhysicalMutation,
    ) -> bool {
        if !prepared.selected_segment_rewrite() {
            return false;
        }
        let (root, _) = self.root_owner.snapshot();
        if let Some(source) = prepared.extent_copy_source() {
            return self.current_extent_source(&root, source.record()).ok() != Some(source);
        }
        root.generation() != prepared.source_root_generation()
    }

    pub(in crate::physical_runtime::record_serving::publication::director) fn prepare_selected_segment_rewrite(
        &self,
        placement: crate::physical_runtime::AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        pages: u32,
    ) -> PhysicalMutationPreparationOutcome {
        if let Err(outcome) = self.require_preparation_health() {
            return outcome;
        }
        if pages == 0
            || u64::from(pages) * u64::from(self.format.declaration().page_size().bytes())
                > 256 * 1024
        {
            return map_record_denial(RecordAppendDenial::PhysicalPressure);
        }
        if !placement.admits(self.format) {
            return map_record_denial(RecordAppendDenial::PlacementFormatMismatch);
        }
        let (root, _) = self.root_owner.snapshot();
        let Some(record) = root.last_inline_record() else {
            return map_record_denial(RecordAppendDenial::PublishedLayoutDamaged);
        };
        let span_start = match self.selected_rewrite_span_start(placement, pages) {
            Ok(start) => start,
            Err(RecordAppendError::Denied(denial)) => return map_record_denial(denial),
            Err(_) => return map_record_denial(RecordAppendDenial::PublishedLayoutDamaged),
        };
        let digest =
            super::super::rewrite_span_selection::rewrite_basis_digest(record, pages, span_start);
        let group_queue_admission = match self.group_queue_admission_tick() {
            Ok(tick) => tick,
            Err(outcome) => return outcome,
        };
        let admitted = match self.admit_mutation_preparation(
            placement,
            crate::physical_runtime::PhysicalManifestCapacityTransition::PreserveCurrent,
            digest,
            request,
            PhysicalMutationOperationFamily::SegmentRewrite,
        ) {
            Ok(admitted) => admitted,
            Err(outcome) => return outcome,
        };
        let PhysicalMutationPreparationAdmission::Prepared(admitted) = admitted else {
            return admitted_terminal(admitted);
        };
        let page_bytes = u64::from(self.format.declaration().page_size().bytes());
        let batch = RecordAppendBatch::from_prepared_record_bytes(vec![vec![0]]);
        TransitionOutcome::success(PhysicalMutationPreparationSuccess::Prepared(
            PreparedPhysicalMutation::new(
                admitted.admission,
                batch,
                CanonicalPayloadMaterializationObservation::default(),
                PreparedPhysicalMutationContext {
                    blob_record_kind: None,
                    selected_content_class: worth_store_physical_format::SelectedRecordContentClass::UnknownLegacy,
                    inline_only: false,
                    derived_directory_basis: None,
                    reuse_declaration_basis: None,
                    placement,
                    manifest_capacity_transition:
                        crate::physical_runtime::PhysicalManifestCapacityTransition::PreserveCurrent,
                    deadline: admitted.deadline,
                    group_queue_admission,
                    signal_profile: self.signal_profile,
                    durability_policy_basis: self.durability_policy_basis.clone(),
                    resources: PhysicalMutationResourceShape::prepared(1, page_bytes * u64::from(pages)),
                    start: crate::physical_runtime::PhysicalMutationRuntimeOwner::start_port(
                        &self.mutations,
                    ).with_interruption(admitted.interruption),
                    selected_segment_rewrite: false,
                    rewrite_pages: 0,
                    source_root_generation: 0,
                    rewrite_anchor: None,
                },
            )
            .mark_selected_segment_rewrite(root.generation(), pages, None),
        ))
        .into()
    }
}
