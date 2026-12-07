use worth_proof::TransitionOutcome;
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::RecordFrameCoordinate;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalExecutorCommand, PhysicalMutationWorkRequest,
    PhysicalWorkAdmission, PhysicalWorkScope, RecordPublicationStage,
};

use super::{
    CanonicalRecordMutationFailure, CanonicalRecordMutationPort, PreparedCanonicalRecordMutation,
};

impl CanonicalRecordMutationPort {
    pub(in crate::physical_runtime) fn prepare_retirement_candidate_retry(
        &self,
        stage: RecordPublicationStage,
        coordinate: RecordFrameCoordinate,
        payload: &[u8],
        scope: super::super::RetirementCandidateRetryScope,
    ) -> Result<PreparedCanonicalRecordMutation, CanonicalRecordMutationFailure> {
        let work = self.admit_range(stage, coordinate)?;
        let identity = work.intent().identity();
        let command = PhysicalExecutorCommand::retirement_candidate_retry(work, payload, scope)
            .map_err(|failure| CanonicalRecordMutationFailure::command(identity, failure))?;
        Ok(self.prepared(
            command,
            crate::physical_runtime::PhysicalWorkRecoveryTarget::Range(coordinate),
        ))
    }
    pub(in crate::physical_runtime) fn prepare_new_artifact(
        &self,
        stage: RecordPublicationStage,
        coordinate: RecordFrameCoordinate,
        payload: impl Into<Box<[u8]>>,
        allocation: Option<super::super::arena::UnreachedExtentAllocation>,
    ) -> Result<PreparedCanonicalRecordMutation, CanonicalRecordMutationFailure> {
        let work = self.admit_range(stage, coordinate)?;
        let identity = work.intent().identity();
        let command = match allocation {
            Some(allocation) => {
                PhysicalExecutorCommand::new_artifact_in_extent(work, payload, allocation)
            }
            None => PhysicalExecutorCommand::new_artifact(work, payload),
        }
        .map_err(|failure| CanonicalRecordMutationFailure::command(identity, failure))?;
        Ok(self.prepared(
            command,
            crate::physical_runtime::PhysicalWorkRecoveryTarget::Range(coordinate),
        ))
    }

    fn admit_range(
        &self,
        stage: RecordPublicationStage,
        coordinate: RecordFrameCoordinate,
    ) -> Result<crate::physical_runtime::ResourceAdmittedPhysicalWork, CanonicalRecordMutationFailure>
    {
        let runtime = self.runtime()?;
        let ready = self.request_ready(
            &runtime,
            stage,
            PhysicalWorkScope::one(coordinate),
            ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
        )?;
        self.dispatch_ready(&runtime, ready, PhysicalDispatchRoute::RecordWrite)
    }

    pub(super) fn runtime(
        &self,
    ) -> Result<
        std::sync::Arc<crate::physical_runtime::instance::PhysicalStoreWorkRuntime>,
        CanonicalRecordMutationFailure,
    > {
        self.runtime
            .upgrade()
            .ok_or_else(CanonicalRecordMutationFailure::runtime_released)
    }

    pub(super) fn request_ready(
        &self,
        runtime: &crate::physical_runtime::instance::PhysicalStoreWorkRuntime,
        stage: RecordPublicationStage,
        scope: PhysicalWorkScope,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<crate::physical_runtime::ReadyPhysicalWork, CanonicalRecordMutationFailure> {
        let request = PhysicalMutationWorkRequest::publication(
            scope,
            self.record.mutation_basis(stage),
            self.record.security(),
            durability,
        )
        .map_err(|_| CanonicalRecordMutationFailure::submission_rejected())?;
        let receipt = match self.submission.submit(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => return Err(CanonicalRecordMutationFailure::submission_rejected()),
        };
        let identity = receipt.identity();
        let admitted = PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        )
        .map_err(|failure| CanonicalRecordMutationFailure::pre_effect(identity, failure))?;
        runtime
            .readiness
            .request(admitted)
            .map_err(|failure| CanonicalRecordMutationFailure::pre_effect(identity, failure))
    }

    /// Dispatches `ready` on `route` once its submission and the serving
    /// health are still current.
    pub(super) fn dispatch_ready(
        &self,
        runtime: &crate::physical_runtime::instance::PhysicalStoreWorkRuntime,
        ready: crate::physical_runtime::ReadyPhysicalWork,
        route: PhysicalDispatchRoute,
    ) -> Result<crate::physical_runtime::ResourceAdmittedPhysicalWork, CanonicalRecordMutationFailure>
    {
        let identity = ready.intent().identity();
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(|failure| CanonicalRecordMutationFailure::pre_effect(identity, failure))?;
        self.dispatch
            .admit(ready, route)
            .map_err(|failure| CanonicalRecordMutationFailure::dispatch(identity, failure))
    }

    pub(super) fn prepared(
        &self,
        command: PhysicalExecutorCommand,
        target: crate::physical_runtime::PhysicalWorkRecoveryTarget,
    ) -> PreparedCanonicalRecordMutation {
        PreparedCanonicalRecordMutation {
            identity: command.identity(),
            execution: self.execution.clone(),
            command,
            target,
        }
    }
}
