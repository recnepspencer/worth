use std::sync::{Arc, Weak};

use crate::physical_runtime::shutdown::ShutdownFence;

use worth_proof::NonEmpty;
use worth_proof::TransitionOutcome;

mod admission;
mod blob_append;
mod blob_reclaim;

use super::RecordPublicationDirector;
use crate::physical_runtime::{
    record_serving::{
        publication::{
            PhysicalManifestCapacityTransition, PhysicalMutationPreparationOutcome,
            PhysicalMutationPreparationStale,
        },
        AdmittedRecordPlacementPolicy, RecordAppendBatch,
    },
    PhysicalMutationIdempotencyIssuanceDenial, PhysicalMutationIdempotencyKey,
    PhysicalMutationIdempotencyMaterial, PhysicalMutationRequest,
};

#[derive(Clone)]
pub struct PhysicalRecordSubmission {
    pub(super) director: Weak<RecordPublicationDirector>,
    fence: Option<Arc<ShutdownFence>>,
}

#[cfg_attr(not(feature = "certification-test-authority"), allow(dead_code))]
impl PhysicalRecordSubmission {
    pub(super) const fn new(director: Weak<RecordPublicationDirector>) -> Self {
        Self {
            director,
            fence: None,
        }
    }

    pub fn issue_idempotency_key(
        &self,
        material: PhysicalMutationIdempotencyMaterial,
    ) -> Result<PhysicalMutationIdempotencyKey, PhysicalMutationIdempotencyIssuanceDenial> {
        let _operation = self
            .enter()
            .map_err(PhysicalMutationIdempotencyIssuanceDenial::Shutdown)?;
        let director = self
            .director
            .upgrade()
            .ok_or(PhysicalMutationIdempotencyIssuanceDenial::DurabilityAuthorityReleased)?;
        director.roots.idempotency.issue_key(material)
    }

    pub fn prepare_durable_append(
        &self,
        batch: RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_durable_append(
            batch,
            placement,
            PhysicalManifestCapacityTransition::PreserveCurrent,
            request,
        )
    }

    pub fn prepare_durable_append_with_manifest_capacity_transition(
        &self,
        batch: RecordAppendBatch,
        placement: AdmittedRecordPlacementPolicy,
        manifest_capacity_transition: PhysicalManifestCapacityTransition,
        request: PhysicalMutationRequest,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_durable_append(batch, placement, manifest_capacity_transition, request)
    }

    pub fn rewrite_selected_inline_segment(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_selected_segment_rewrite(placement, request, 1)
    }

    /// Rewrites one current extent-backed record into its next extent
    /// generation, preserving record identity and payload bytes.
    pub fn rewrite_selected_extent_record(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        record: super::super::super::PhysicalRecordId,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_extent_record_rewrite(placement, request, record.persisted())
    }

    pub fn rewrite_selected_inline_pages(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        pages: u32,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_selected_segment_rewrite(placement, request, pages)
    }

    /// Names `count` current inline segment files and partitions them into
    /// separately atomic rewrites before any of those rewrites is admitted.
    pub fn plan_inline_artifact_rewrites(
        &self,
        count: u32,
    ) -> Result<
        Vec<super::artifact_scope::PlannedInlineRewriteArtifact>,
        super::artifact_scope::InlineArtifactRewritePlanDenial,
    > {
        let director = self.admitted_director().map_err(|_| {
            super::artifact_scope::InlineArtifactRewritePlanDenial::PublicationAuthorityReleased
        })?;
        director.plan_inline_artifact_rewrites(count)
    }

    pub fn rewrite_planned_inline_artifact(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        artifact: super::artifact_scope::PlannedInlineRewriteArtifact,
    ) -> PhysicalMutationPreparationOutcome {
        let director = match self.admitted_director() {
            Ok(admission) => admission,
            Err(denial) => return TransitionOutcome::stale(denial).into(),
        };
        director.prepare_planned_inline_artifact(placement, request, artifact)
    }

    pub(in crate::physical_runtime) fn cancel_prepared_before_group_seal(
        &self,
        prepared: crate::physical_runtime::PreparedPhysicalMutation,
    ) -> crate::physical_runtime::PhysicalPreSealCancellationOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalPreSealCancellationOutcome::NotCancelled {
                prepared,
                cause: crate::physical_runtime::PhysicalPreSealCancellationDenial::
                    DurabilityAuthorityReleased,
            };
        };
        director.cancel_prepared_before_group_seal(prepared)
    }

    pub(in crate::physical_runtime) fn append_prepared_wal_group(
        &self,
        members: NonEmpty<crate::physical_runtime::PreparedPhysicalMutation>,
    ) -> crate::physical_runtime::PhysicalWalGroupAppendOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalWalGroupAppendOutcome::NotAdmitted {
                members,
                cause: crate::physical_runtime::PhysicalWalGroupAppendFailureCause::RuntimeReleased,
            };
        };
        let members = match director.plan_prepared_group_for_wal(members) {
            Ok(members) => members,
            Err((members, denial)) => {
                return crate::physical_runtime::PhysicalWalGroupAppendOutcome::NotAdmitted {
                    members,
                    cause: crate::physical_runtime::PhysicalWalGroupAppendFailureCause::Reservation(
                        crate::physical_runtime::PhysicalWalReservationDenial::DataPlanning(denial),
                    ),
                }
            }
        };
        director.roots.wal.append_prepared_group(members)
    }

    pub(in crate::physical_runtime) fn continue_prepared_wal_group(
        &self,
        continuation: crate::physical_runtime::PhysicalWalGroupAppendContinuation,
    ) -> crate::physical_runtime::PhysicalWalGroupAppendOutcome {
        let Ok(director) = self.admitted_director() else {
            return continuation.runtime_released();
        };
        director.roots.wal.continue_prepared_group(continuation)
    }

    pub fn wal_observation(&self) -> Option<crate::physical_runtime::PhysicalWalObservation> {
        self.admitted_director()
            .ok()
            .map(|director| director.roots.wal.observation())
    }

    pub(in crate::physical_runtime) fn synchronize_appended_wal_group(
        &self,
        appended: crate::physical_runtime::SealedPhysicalDurabilityGroupMembers,
    ) -> crate::physical_runtime::PhysicalWalGroupBarrierOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalWalGroupBarrierOutcome::BarrierNotStarted {
                appended,
                cause:
                    crate::physical_runtime::PhysicalWalGroupBarrierFailureCause::RuntimeReleased,
            };
        };
        director.roots.wal_barrier.synchronize_appended_group(
            appended,
            crate::physical_runtime::durability::WalCommitRequirement::StoreDefault,
        )
    }

    pub(in crate::physical_runtime) fn dispatch_wal_durable_data(
        &self,
        durable: crate::physical_runtime::WalDurablePhysicalMutation,
    ) -> crate::physical_runtime::PhysicalDataDispatchOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalDataDispatchOutcome::NotStarted {
                durable,
                cause:
                    crate::physical_runtime::PhysicalDataDispatchFailureCause::PublicationAuthorityReleased,
            };
        };
        director.dispatch_wal_durable_data(durable)
    }

    pub(in crate::physical_runtime) fn join_data_settled_group(
        &self,
        basis: crate::physical_runtime::PhysicalDurabilityGroupBasis,
        members: NonEmpty<crate::physical_runtime::DataSettledPhysicalMutation>,
    ) -> crate::physical_runtime::PhysicalDataSettledGroupAdmissionOutcome {
        let Ok(director) = self.admitted_director() else {
            return Err(
                crate::physical_runtime::RejectedDataSettledPhysicalMutationMembers::
                    runtime_released(members),
            );
        };
        let identity = members.as_slice()[0].mutation_identity();
        if identity.store_identity() != director.roots.durability.store_identity() {
            return Err(
                crate::physical_runtime::RejectedDataSettledPhysicalMutationMembers::foreign_store(
                    members,
                ),
            );
        }
        if identity.runtime_identity() != director.roots.durability.runtime_identity() {
            return Err(
                crate::physical_runtime::RejectedDataSettledPhysicalMutationMembers::stale_runtime(
                    members,
                ),
            );
        }
        crate::physical_runtime::DataSettledPhysicalMutationMembers::admit(basis, members)
    }

    pub(in crate::physical_runtime) fn prepare_root_publication(
        &self,
        settled: crate::physical_runtime::DataSettledPhysicalMutationMembers,
    ) -> crate::physical_runtime::PhysicalRootPublicationPreparationOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::
                runtime_released(settled);
        };
        crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::from_result(
            director.roots.prepare_settled_root_publication(settled),
        )
    }

    pub(in crate::physical_runtime) fn continue_root_publication_preparation(
        &self,
        planning: crate::physical_runtime::RootPublicationPlanningMembers,
    ) -> crate::physical_runtime::PhysicalRootPublicationPreparationOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::from_result(
                Err(
                    crate::physical_runtime::durability::PhysicalRootPublicationPreparationFailure::
                        PlanningAuthorityReleased { planning },
                ),
            );
        };
        crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::from_result(
            director
                .roots
                .continue_root_publication_preparation(planning),
        )
    }

    pub(in crate::physical_runtime) fn continue_root_publication_candidate(
        &self,
        candidate: crate::physical_runtime::RootPublicationCandidatePlan,
    ) -> crate::physical_runtime::PhysicalRootPublicationPreparationOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::from_result(
                Err(
                    crate::physical_runtime::durability::PhysicalRootPublicationPreparationFailure::
                        CandidateAuthorityReleased { candidate },
                ),
            );
        };
        crate::physical_runtime::PhysicalRootPublicationPreparationOutcome::from_result(
            director
                .roots
                .continue_root_publication_candidate(candidate),
        )
    }

    pub(in crate::physical_runtime) fn replace_prepared_root(
        &self,
        prepared: crate::physical_runtime::RootPublicationPreparedPhysicalMutationMembers,
    ) -> crate::physical_runtime::PhysicalRootReplacementOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalRootReplacementOutcome::runtime_released(
                prepared,
            );
        };
        director.replace_prepared_root(prepared)
    }

    pub(in crate::physical_runtime) fn synchronize_replaced_root_namespace(
        &self,
        replaced: crate::physical_runtime::RootReplacedPhysicalMutationMembers,
    ) -> crate::physical_runtime::PhysicalRootNamespaceDurabilityOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalRootNamespaceDurabilityOutcome::
                runtime_released(replaced);
        };
        director.synchronize_replaced_root_namespace(replaced)
    }

    pub(in crate::physical_runtime) fn advance_namespace_durable_root(
        &self,
        durable: crate::physical_runtime::RootNamespaceDurablePhysicalMutationMembers,
    ) -> crate::physical_runtime::PhysicalCurrentRootAdvanceOutcome {
        let Ok(director) = self.admitted_director() else {
            return crate::physical_runtime::PhysicalCurrentRootAdvanceOutcome::
                InspectionRequired(
                    crate::physical_runtime::IndeterminatePhysicalCurrentRootAdvance::
                        publication_authority_released(durable),
                );
        };
        director.advance_namespace_durable_root(durable)
    }
}
