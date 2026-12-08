use std::sync::Arc;

use crate::physical_runtime::cache::staging::ForegroundWriteAllocationGrant;

use super::RootStateOwner;
use crate::physical_runtime::durability::{
    PhysicalRootPublicationPreparationFailure as RootPublicationPreparationFailure,
    RootCandidateSynchronizationFailure,
};
use crate::physical_runtime::record_serving::{
    frames::publication_artifacts::PublicationRecordArtifacts,
    publication::{write_root_candidate_artifacts, RootCandidateWriteFailure},
    RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    RootPublicationCandidatePlan, RootPublicationPreparedPhysicalMutationMembers,
};

impl RootStateOwner {
    #[cfg_attr(not(feature = "certification-test-authority"), allow(dead_code))]
    pub(in super::super) fn continue_root_publication_candidate(
        &self,
        candidate: RootPublicationCandidatePlan,
    ) -> Result<RootPublicationPreparedPhysicalMutationMembers, RootPublicationPreparationFailure>
    {
        let Some(runtime) = self.runtime.upgrade() else {
            return Err(
                RootPublicationPreparationFailure::CandidateAuthorityReleased { candidate },
            );
        };
        let allocation = match self
            .residency
            .begin_foreground_write_operation(candidate.allocation_bytes())
        {
            Ok(allocation) => allocation,
            Err(denial) => {
                return Err(RootPublicationPreparationFailure::CandidateAdmission {
                    candidate,
                    cause: RecordAppendError::Denied(RecordAppendDenial::from_residency(denial)),
                })
            }
        };
        self.prepare_root_publication_candidate(runtime, candidate, allocation)
    }

    pub(in super::super) fn prepare_root_publication_candidate(
        &self,
        runtime: Arc<crate::physical_runtime::instance::PhysicalStoreWorkRuntime>,
        candidate: RootPublicationCandidatePlan,
        allocation: ForegroundWriteAllocationGrant,
    ) -> Result<RootPublicationPreparedPhysicalMutationMembers, RootPublicationPreparationFailure>
    {
        let declaration = match candidate.frame_set() {
            Ok(declaration) => declaration,
            Err(denial) => {
                return Err(RootPublicationPreparationFailure::CandidateAdmission {
                    candidate,
                    cause: RecordAppendError::Denied(denial),
                })
            }
        };
        let mut residency = match self
            .residency
            .begin_candidate_publication(&allocation, declaration)
        {
            Ok(residency) => residency,
            Err(denial) => {
                return Err(RootPublicationPreparationFailure::CandidateAdmission {
                    candidate,
                    cause: RecordAppendError::Denied(denial),
                })
            }
        };
        let (mut candidate_basis, plan) = candidate.into_write_parts();
        candidate_basis.mark_effect_started();
        let artifacts = PublicationRecordArtifacts::new(&self.mutation);
        let written = match write_root_candidate_artifacts(&artifacts, plan, &mut residency) {
            Ok(written) => written,
            Err(RootCandidateWriteFailure::RetryableNoEffect {
                plan,
                failed_artifact,
                cause,
            }) => {
                let candidate = candidate_basis.restore_proven_no_effect(plan);
                return Err(
                    RootPublicationPreparationFailure::CandidateWriteNotStarted {
                        candidate,
                        failed_artifact,
                        cause,
                    },
                );
            }
            Err(RootCandidateWriteFailure::InspectionRequired {
                plan,
                completed_artifacts,
                failed_artifact,
                cause,
            }) => {
                candidate_basis.require_inspection();
                runtime.health.revoke();
                let candidate = candidate_basis.restore_inspection_required(plan);
                return Err(RootPublicationPreparationFailure::CandidateWrite {
                    candidate,
                    completed_artifacts,
                    failed_artifact,
                    cause,
                });
            }
        };
        let mut candidate = candidate_basis.complete_write(written.plan, written.artifacts);
        if let Err(violation) = residency.require_complete() {
            candidate.require_inspection();
            runtime.health.revoke();
            return Err(
                RootPublicationPreparationFailure::CandidateFrameSetIncomplete {
                    candidate,
                    violation,
                },
            );
        }
        self.synchronize_root_publication_candidate(runtime, candidate)
    }

    fn synchronize_root_publication_candidate(
        &self,
        runtime: Arc<crate::physical_runtime::instance::PhysicalStoreWorkRuntime>,
        mut candidate: crate::physical_runtime::WrittenRootPublicationCandidate,
    ) -> Result<RootPublicationPreparedPhysicalMutationMembers, RootPublicationPreparationFailure>
    {
        // Concurrent synchronizations (`candidate_synchronization`) settle in
        // canonical order: `completed` is the prefix before the first failure.
        let artifacts = candidate.candidate().artifacts().to_vec();
        let scopes = artifacts
            .iter()
            .map(|&artifact| {
                PhysicalRootPublicationWorkScope::new(
                    candidate.identity(),
                    PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact },
                )
                .expect("a root candidate manifest never targets the bootstrap catalog")
            })
            .collect::<Vec<_>>();
        let results = self.synchronize_candidate_artifacts(&scopes);
        let mut synchronized = Vec::with_capacity(artifacts.len());
        for (artifact, result) in artifacts.into_iter().zip(results) {
            let result =
                result.expect("a synchronization is left untaken only after an earlier one failed");
            if super::candidate_synchronization::synchronized(&result) {
                synchronized.extend(result.ok());
                continue;
            }
            let cause = match result {
                Err(cause) => RootCandidateSynchronizationFailure::Work(cause),
                Ok(settlement) => RootCandidateSynchronizationFailure::Settlement {
                    fate: settlement.evidence().fate(),
                    recovery: settlement.recovery_disposition(),
                },
            };
            candidate.require_inspection();
            runtime.health.revoke();
            return Err(
                RootPublicationPreparationFailure::CandidateSynchronization {
                    candidate,
                    completed: synchronized.into_boxed_slice(),
                    artifact,
                    cause,
                },
            );
        }
        let (group, members, candidate, transition) = candidate.into_parts();
        Ok(RootPublicationPreparedPhysicalMutationMembers::new(
            transition.identity(),
            group,
            members,
            candidate,
            synchronized.into_boxed_slice(),
            transition,
        ))
    }
}
