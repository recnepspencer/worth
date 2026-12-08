use worth_proof::TransitionOutcome;

use super::RecordPublicationDirector;
mod admission_failure;
mod blob_record;
mod maintenance_member;
mod protected_index;
use crate::physical_runtime::{
    durability::{
        AdmittedPhysicalMutation, PhysicalMutationIdempotencyRegistryAdmission,
        PhysicalMutationIdempotencyRegistryAdmissionError,
        PhysicalMutationIdempotencyRegistryDenial, PhysicalMutationOperationFamily,
    },
    record_serving::{
        planning::batch_placement::preflight_placement,
        publication::{
            prepare_canonical_payload, CanonicalPayloadPreparationError,
            CanonicalRecordAppendPayload, PhysicalMutationPreparationDeferred,
            PhysicalMutationPreparationDenial, PhysicalMutationPreparationFailure,
            PhysicalMutationPreparationOutcome, PhysicalMutationPreparationRebindRequired,
            PhysicalMutationPreparationStale, PhysicalMutationPreparationSuccess,
            PhysicalMutationResourceShape, PreparedPhysicalMutation,
            PreparedPhysicalMutationContext,
        },
        AdmittedRecordPlacementPolicy, RecordAppendBatch, RecordAppendDenial, RecordAppendError,
    },
    work::PhysicalMutationIdentityReservationError,
    PhysicalGroupQueueAdmissionTick, PhysicalMutationDeadline, PhysicalMutationIdempotencyKey,
    PhysicalMutationRequest, PhysicalMutationRequestFingerprint, PhysicalWorkSubmissionFailure,
    PhysicalWorkSubmissionStale,
};
use admission_failure::map_idempotency_admission;
pub(super) use maintenance_member::MaintenancePayload;
pub(super) use protected_index::ProtectedAppendKind;

pub(super) struct AdmittedMutationPreparation {
    pub(super) admission: AdmittedPhysicalMutation,
    pub(super) deadline: PhysicalMutationDeadline,
    pub(super) interruption: Option<std::sync::Arc<worth_execution::ExecutionInterruptionView>>,
}

pub(super) enum PhysicalMutationPreparationAdmission {
    Prepared(AdmittedMutationPreparation),
    Completed(crate::physical_runtime::CompletedPhysicalMutation),
    ProvenNoEffect(crate::physical_runtime::ProvenNoEffectPhysicalMutation),
    Indeterminate(crate::physical_runtime::IndeterminatePhysicalMutation),
}

impl RecordPublicationDirector {
    pub(super) fn prepare_durable_append(
        &self,
        batch: RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: crate::physical_runtime::PhysicalManifestCapacityTransition,
        request: PhysicalMutationRequest,
    ) -> PhysicalMutationPreparationOutcome {
        self.prepare_durable_append_classified(
            batch,
            placement,
            manifest_capacity_transition,
            request,
            ProtectedAppendKind::Ordinary,
        )
    }

    pub(super) fn prepare_durable_append_classified(
        &self,
        batch: RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: crate::physical_runtime::PhysicalManifestCapacityTransition,
        request: PhysicalMutationRequest,
        classified: ProtectedAppendKind,
    ) -> PhysicalMutationPreparationOutcome {
        self.prepare_durable_append_with_released_fingerprint(
            batch,
            placement,
            manifest_capacity_transition,
            request,
            classified,
            None,
        )
    }

    fn prepare_durable_append_with_released_fingerprint(
        &self,
        batch: RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: crate::physical_runtime::PhysicalManifestCapacityTransition,
        request: PhysicalMutationRequest,
        classified: ProtectedAppendKind,
        released_descriptor: Option<worth_store_physical_format::BlobReclaimDescriptorV3>,
    ) -> PhysicalMutationPreparationOutcome {
        if let Err(outcome) = self.require_preparation_health() {
            return outcome;
        }
        if let Err(outcome) = self.preflight_durable_append(
            &batch,
            placement,
            manifest_capacity_transition,
            classified.blob_kind(),
            classified.inline_only(),
        ) {
            return outcome;
        }
        let payload = match canonical_payload(batch) {
            Ok(payload) => payload,
            Err(outcome) => return outcome,
        };
        if let Err(denial) = protected_index::validate_prepared_payload(&payload.batch, &classified)
        {
            return map_record_denial(denial);
        }
        let fingerprint_payload_digest = if let Some(descriptor) = released_descriptor {
            let base = match RecordAppendBatch::builder()
                .push_owned(descriptor.request_fingerprint_descriptor_bytes())
                .build()
            {
                Ok(base) => base,
                Err(denial) => return map_record_denial(denial),
            };
            match canonical_payload(base) {
                Ok(base) => base.digest,
                Err(outcome) => return outcome,
            }
        } else {
            payload.digest
        };
        let group_queue_admission = match self.group_queue_admission_tick() {
            Ok(tick) => tick,
            Err(outcome) => return outcome,
        };
        let admitted = match self.admit_mutation_preparation(
            placement,
            manifest_capacity_transition,
            fingerprint_payload_digest,
            request,
            classified.operation_family(),
        ) {
            Ok(admitted) => admitted,
            Err(outcome) => return outcome,
        };
        let PhysicalMutationPreparationAdmission::Prepared(admitted) = admitted else {
            return admitted_terminal(admitted);
        };
        let resources =
            PhysicalMutationResourceShape::prepared(payload.record_count, payload.payload_bytes);
        TransitionOutcome::success(PhysicalMutationPreparationSuccess::Prepared(
            PreparedPhysicalMutation::new(
                admitted.admission,
                payload.batch,
                payload.materialization,
                PreparedPhysicalMutationContext {
                    placement,
                    manifest_capacity_transition,
                    deadline: admitted.deadline,
                    group_queue_admission,
                    signal_profile: self.roots.signal_profile,
                    durability_policy_basis: self.roots.durability_policy_basis.clone(),
                    resources,
                    start: crate::physical_runtime::PhysicalMutationRuntimeOwner::start_port(
                        &self.roots.mutations,
                    )
                    .with_interruption(admitted.interruption),
                    selected_segment_rewrite: false,
                    rewrite_pages: 0,
                    source_root_generation: 0,
                    rewrite_anchor: None,
                    blob_record_kind: classified.blob_kind(),
                    selected_content_class: classified.selected_content_class(),
                    inline_only: classified.inline_only(),
                    derived_directory_basis: classified.directory_basis(),
                    reuse_declaration_basis: classified.reuse_declaration_basis(),
                },
            ),
        ))
        .into()
    }

    pub(super) fn require_preparation_health(
        &self,
    ) -> Result<(), PhysicalMutationPreparationOutcome> {
        let runtime = self.roots.runtime.upgrade().ok_or_else(|| {
            stale_preparation(PhysicalMutationPreparationStale::PublicationAuthorityReleased)
        })?;
        runtime
            .health
            .permit()
            .map(|_| ())
            .map_err(|()| map_record_denial(RecordAppendDenial::ServingRequiresInspection))
    }

    pub(super) fn group_queue_admission_tick(
        &self,
    ) -> Result<PhysicalGroupQueueAdmissionTick, PhysicalMutationPreparationOutcome> {
        self.roots.runtime.upgrade().ok_or_else(|| {
            stale_preparation(PhysicalMutationPreparationStale::PublicationAuthorityReleased)
        })?;
        Ok(PhysicalGroupQueueAdmissionTick::ORIGIN)
    }

    fn preflight_durable_append(
        &self,
        batch: &RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: crate::physical_runtime::PhysicalManifestCapacityTransition,
        blob_record_kind: Option<worth_store_physical_format::BlobRecordKind>,
        inline_only: bool,
    ) -> Result<(), PhysicalMutationPreparationOutcome> {
        if !placement.admits(self.roots.format) {
            return Err(TransitionOutcome::denied(
                PhysicalMutationPreparationDenial::RecordAppend(
                    RecordAppendDenial::PlacementFormatMismatch,
                ),
            )
            .into());
        }
        batch
            .preflight(self.roots.access)
            .map_err(map_record_denial)?;
        preflight_placement(
            self.roots.format,
            placement,
            batch,
            blob_record_kind,
            inline_only,
        )
        .map_err(map_record_preflight)?;
        if manifest_capacity_transition
            == crate::physical_runtime::PhysicalManifestCapacityTransition::PreserveCurrent
            && placement.manifest_capacity().get()
                != self.roots.root_owner.snapshot().0.node_capacity()
        {
            return Err(map_record_denial(
                RecordAppendDenial::ManifestCapacityMigrationRequired,
            ));
        }
        Ok(())
    }

    pub(super) fn admit_mutation_preparation(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: crate::physical_runtime::PhysicalManifestCapacityTransition,
        payload_digest: [u8; 32],
        request: PhysicalMutationRequest,
        family: PhysicalMutationOperationFamily,
    ) -> Result<PhysicalMutationPreparationAdmission, PhysicalMutationPreparationOutcome> {
        let (key, deadline, durability_request, interruption) = request.into_parts();
        let lease = key.lease();
        let fingerprint = self
            .derive_record_append_fingerprint(
                placement,
                manifest_capacity_transition,
                payload_digest,
                durability_request,
                family,
            )
            .map_err(|()| canonical_request_failure())?;
        let admission = self
            .admit_idempotency_binding(key, fingerprint)
            .map_err(map_idempotency_admission)?;
        let admission = match admission {
            PhysicalMutationIdempotencyRegistryAdmission::Fresh(binding) => {
                AdmittedPhysicalMutation::Fresh(binding)
            }
            PhysicalMutationIdempotencyRegistryAdmission::DuplicateUnresolved(existing) => {
                AdmittedPhysicalMutation::DuplicateUnresolved { existing, lease }
            }
            PhysicalMutationIdempotencyRegistryAdmission::ProvenNoEffect(terminal) => {
                return Ok(PhysicalMutationPreparationAdmission::ProvenNoEffect(
                    terminal,
                ))
            }
            PhysicalMutationIdempotencyRegistryAdmission::Completed(fact) => {
                return Ok(PhysicalMutationPreparationAdmission::Completed(
                    crate::physical_runtime::CompletedPhysicalMutation::from_fact(&fact),
                ))
            }
            PhysicalMutationIdempotencyRegistryAdmission::Indeterminate(fate) => {
                return Ok(PhysicalMutationPreparationAdmission::Indeterminate(fate))
            }
        };
        Ok(PhysicalMutationPreparationAdmission::Prepared(
            AdmittedMutationPreparation {
                admission,
                deadline,
                interruption,
            },
        ))
    }

    fn admit_idempotency_binding(
        &self,
        key: PhysicalMutationIdempotencyKey,
        fingerprint: PhysicalMutationRequestFingerprint,
    ) -> Result<
        PhysicalMutationIdempotencyRegistryAdmission,
        PhysicalMutationIdempotencyRegistryAdmissionError<PhysicalMutationIdentityReservationError>,
    > {
        self.roots
            .idempotency
            .admit_unallocated_with(key, fingerprint, || {
                self.roots
                    .mutation_identity
                    .reserve_mutation_identity()
                    .map(|receipt| {
                        crate::physical_runtime::PhysicalMutationIdentity::from_reserved_operation(
                            receipt.identity(),
                        )
                    })
            })
    }
}

pub(super) fn stale_preparation(
    stale: PhysicalMutationPreparationStale,
) -> PhysicalMutationPreparationOutcome {
    TransitionOutcome::stale(stale).into()
}

fn canonical_payload(
    batch: RecordAppendBatch,
) -> Result<CanonicalRecordAppendPayload, PhysicalMutationPreparationOutcome> {
    prepare_canonical_payload(batch).map_err(|error| match error {
        CanonicalPayloadPreparationError::RecordSlots { required_records } => {
            TransitionOutcome::deferred(PhysicalMutationPreparationDeferred::PreparedRecordSlots {
                required_records,
            })
            .into()
        }
        CanonicalPayloadPreparationError::PayloadBytes { required_bytes } => {
            TransitionOutcome::deferred(PhysicalMutationPreparationDeferred::PreparedPayloadBytes {
                required_bytes,
            })
            .into()
        }
        CanonicalPayloadPreparationError::Failed(failure) => {
            TransitionOutcome::failed(PhysicalMutationPreparationFailure::Stream(failure)).into()
        }
    })
}

fn map_record_preflight(error: RecordAppendError) -> PhysicalMutationPreparationOutcome {
    match error {
        RecordAppendError::Denied(denial) => map_record_denial(denial),
        _ => canonical_request_failure(),
    }
}

pub(super) fn map_record_denial(denial: RecordAppendDenial) -> PhysicalMutationPreparationOutcome {
    TransitionOutcome::denied(PhysicalMutationPreparationDenial::RecordAppend(denial)).into()
}

pub(super) fn canonical_request_failure() -> PhysicalMutationPreparationOutcome {
    TransitionOutcome::failed(PhysicalMutationPreparationFailure::CanonicalRequestRejected).into()
}

pub(super) fn admitted_terminal(
    admitted: PhysicalMutationPreparationAdmission,
) -> PhysicalMutationPreparationOutcome {
    match admitted {
        PhysicalMutationPreparationAdmission::Prepared(_) => canonical_request_failure(),
        PhysicalMutationPreparationAdmission::ProvenNoEffect(terminal) => {
            TransitionOutcome::success(PhysicalMutationPreparationSuccess::ProvenNoEffect(terminal))
                .into()
        }
        PhysicalMutationPreparationAdmission::Completed(terminal) => {
            TransitionOutcome::success(PhysicalMutationPreparationSuccess::Completed(terminal))
                .into()
        }
        PhysicalMutationPreparationAdmission::Indeterminate(terminal) => {
            TransitionOutcome::success(PhysicalMutationPreparationSuccess::Indeterminate(terminal))
                .into()
        }
    }
}
