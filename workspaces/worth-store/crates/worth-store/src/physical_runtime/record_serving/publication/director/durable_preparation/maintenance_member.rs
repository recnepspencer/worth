//! Prepares a maintenance member with its established plan and payload shape.

use crate::physical_runtime::durability::PhysicalMutationOperationFamily;
use crate::physical_runtime::record_serving::{AdmittedRecordPlacementPolicy, RecordAppendBatch};
use crate::physical_runtime::{
    PhysicalManifestCapacityTransition, PhysicalMutationPreparationOutcome,
    PhysicalMutationRequest, PhysicalMutationResourceShape, PhysicalMutationRuntimeOwner,
    PreparedPhysicalMutation, PreparedPhysicalMutationContext,
};
use worth_store_physical_format::SelectedRecordContentClass;

use super::super::super::durable_preparation::CanonicalPayloadMaterializationObservation;
use super::{admitted_terminal, PhysicalMutationPreparationAdmission, RecordPublicationDirector};

pub(in super::super) enum MaintenancePayload {
    Rewrite { bytes: u64 },
    Repack { records: Vec<Vec<u8>>, bytes: u64 },
    RootOnly,
}

impl MaintenancePayload {
    fn materialize(self) -> (RecordAppendBatch, PhysicalMutationResourceShape) {
        let (records, count, bytes) = match self {
            Self::Rewrite { bytes } => (vec![vec![0]], 1, bytes),
            Self::Repack { records, bytes } => {
                let count = u32::try_from(records.len()).unwrap_or(u32::MAX);
                (records, count, bytes)
            }
            Self::RootOnly => (Vec::new(), 0, 0),
        };
        (
            RecordAppendBatch::from_prepared_record_bytes(records),
            PhysicalMutationResourceShape::prepared(count, bytes),
        )
    }
}

impl RecordPublicationDirector {
    pub(in super::super) fn prepare_maintenance_member(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        digest: [u8; 32],
        family: PhysicalMutationOperationFamily,
        payload: MaintenancePayload,
    ) -> Result<PreparedPhysicalMutation, PhysicalMutationPreparationOutcome> {
        let group_queue_admission = self.group_queue_admission_tick()?;
        let capacity = PhysicalManifestCapacityTransition::PreserveCurrent;
        let admitted =
            self.admit_mutation_preparation(placement, capacity, digest, request, family)?;
        let PhysicalMutationPreparationAdmission::Prepared(admitted) = admitted else {
            return Err(admitted_terminal(admitted));
        };
        let start = PhysicalMutationRuntimeOwner::start_port(&self.roots.mutations);
        let start = if matches!(payload, MaintenancePayload::RootOnly) {
            start
        } else {
            start.with_interruption(admitted.interruption)
        };
        let (batch, resources) = payload.materialize();
        Ok(PreparedPhysicalMutation::new(
            admitted.admission,
            batch,
            CanonicalPayloadMaterializationObservation::default(),
            PreparedPhysicalMutationContext {
                blob_record_kind: None,
                selected_content_class: SelectedRecordContentClass::UnknownLegacy,
                inline_only: false,
                derived_directory_basis: None,
                reuse_declaration_basis: None,
                placement,
                manifest_capacity_transition: capacity,
                deadline: admitted.deadline,
                group_queue_admission,
                signal_profile: self.roots.signal_profile,
                durability_policy_basis: self.roots.durability_policy_basis.clone(),
                resources,
                start,
                selected_segment_rewrite: false,
                rewrite_pages: 0,
                source_root_generation: 0,
                rewrite_anchor: None,
            },
        ))
    }
}
