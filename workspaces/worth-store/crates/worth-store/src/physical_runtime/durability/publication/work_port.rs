use std::sync::{Arc, Weak};

use worth_proof::TransitionOutcome;

use crate::physical_runtime::instance::{PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime};
use crate::physical_runtime::record_serving::RecordWorkAdmission;
use crate::physical_runtime::work::PhysicalWorkAdmissionAuthority;
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::RecordArtifactFile;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalExecutorCommand, PhysicalMutationWorkRequest,
    PhysicalPublicationEffect, PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    PhysicalWorkAdmission, PhysicalWorkExecution, PhysicalWorkPreEffectDenial, PhysicalWorkScope,
    PhysicalWorkSubmissionDeferred, PhysicalWorkSubmissionDenial, PhysicalWorkSubmissionFailure,
    PhysicalWorkSubmissionStale, SettledPhysicalWork,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalRootPublicationWorkFailure {
    RuntimeReleased,
    SubmissionDenied(PhysicalWorkSubmissionDenial),
    SubmissionDeferred(PhysicalWorkSubmissionDeferred),
    SubmissionStale(PhysicalWorkSubmissionStale),
    SubmissionFailed(PhysicalWorkSubmissionFailure),
    PreEffect(PhysicalWorkPreEffectDenial),
    Dispatch(crate::physical_runtime::PhysicalDispatchDenial),
    Command(crate::physical_runtime::PhysicalExecutorCommandDenial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRootPublicationWorkFailureCause {
    RuntimeReleased,
    SubmissionDenied,
    SubmissionDeferred,
    SubmissionStale,
    SubmissionFailed,
    PreEffect,
    Dispatch,
    Command,
}

impl PhysicalRootPublicationWorkFailure {
    pub(in crate::physical_runtime) const fn cause(
        &self,
    ) -> PhysicalRootPublicationWorkFailureCause {
        match self {
            Self::RuntimeReleased => PhysicalRootPublicationWorkFailureCause::RuntimeReleased,
            Self::SubmissionDenied(_) => PhysicalRootPublicationWorkFailureCause::SubmissionDenied,
            Self::SubmissionDeferred(_) => {
                PhysicalRootPublicationWorkFailureCause::SubmissionDeferred
            }
            Self::SubmissionStale(_) => PhysicalRootPublicationWorkFailureCause::SubmissionStale,
            Self::SubmissionFailed(_) => PhysicalRootPublicationWorkFailureCause::SubmissionFailed,
            Self::PreEffect(_) => PhysicalRootPublicationWorkFailureCause::PreEffect,
            Self::Dispatch(_) => PhysicalRootPublicationWorkFailureCause::Dispatch,
            Self::Command(_) => PhysicalRootPublicationWorkFailureCause::Command,
        }
    }
}

#[derive(Clone)]
pub(in crate::physical_runtime) struct PhysicalRootPublicationWorkPort {
    runtime: Weak<PhysicalStoreWorkRuntime>,
    execution: PhysicalWorkExecution,
    physical: PhysicalWorkAdmissionAuthority,
    dispatch: PhysicalDispatchAdmissionOwner,
    record: Arc<RecordWorkAdmission>,
}

impl PhysicalRootPublicationWorkPort {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<PhysicalStoreWorkRuntime>,
        generation: crate::physical_runtime::LifecycleGeneration,
        physical: PhysicalWorkAdmissionAuthority,
        dispatch: PhysicalDispatchAdmissionOwner,
        record: Arc<RecordWorkAdmission>,
    ) -> Self {
        Self {
            runtime: Arc::downgrade(runtime),
            execution: PhysicalStoreWorkRuntime::execution(runtime, generation),
            physical,
            dispatch,
            record,
        }
    }

    pub(in crate::physical_runtime) fn root_publication_semantic_bytes(&self) -> usize {
        self.record.root_publication_basis().semantic_byte_width()
    }

    pub(in crate::physical_runtime) fn execute(
        &self,
        scope: PhysicalRootPublicationWorkScope,
    ) -> Result<SettledPhysicalWork, PhysicalRootPublicationWorkFailure> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalRootPublicationWorkFailure::RuntimeReleased)?;
        let request = PhysicalMutationWorkRequest::root_publication(
            scope,
            self.record.root_publication_basis(),
            self.record.security(),
        )
        .map_err(PhysicalRootPublicationWorkFailure::SubmissionDenied)?;
        let receipt = match runtime
            .submission
            .mutation_submission()
            .submit(request)
            .into_raw()
        {
            TransitionOutcome::Success(receipt) => receipt,
            TransitionOutcome::Denied(denial) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionDenied(denial))
            }
            TransitionOutcome::Deferred(deferred) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionDeferred(
                    deferred,
                ))
            }
            TransitionOutcome::Stale(stale) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionStale(stale))
            }
            TransitionOutcome::RebindRequired(rebind) => match rebind {},
            TransitionOutcome::Failed(failure) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionFailed(
                    failure,
                ))
            }
        };
        let admitted = PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        )
        .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        let ready = runtime
            .readiness
            .request(admitted)
            .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        let work = self
            .dispatch
            .admit(ready, Self::route(scope.action()))
            .map_err(PhysicalRootPublicationWorkFailure::Dispatch)?;
        let command = PhysicalExecutorCommand::root_publication_effect(work)
            .map_err(PhysicalRootPublicationWorkFailure::Command)?;
        let settled = self
            .execution
            .execute_physical_work(command)
            .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?
            .into_settled();
        Ok(settled)
    }

    const fn route(action: PhysicalRootPublicationWorkAction) -> PhysicalDispatchRoute {
        match action {
            PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { .. } => {
                PhysicalDispatchRoute::RootCandidateSync
            }
            PhysicalRootPublicationWorkAction::ReplaceBootstrapCatalog => {
                PhysicalDispatchRoute::RootCatalogReplacement
            }
            PhysicalRootPublicationWorkAction::SynchronizeParentNamespace => {
                PhysicalDispatchRoute::RootNamespaceSync
            }
        }
    }

    /// Admits one record-artifact publication effect on the ordinary write lane.
    ///
    /// Retirement uses this for segment removal and the following family sync.
    /// The media effect still synchronizes the parent directory before completion.
    pub(in crate::physical_runtime) fn execute_record_effect(
        &self,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
        permit: Option<crate::physical_runtime::durability::RetirementRemovalPermit>,
    ) -> Result<SettledPhysicalWork, PhysicalRootPublicationWorkFailure> {
        let work = self.admit_record_work(artifact, effect)?;
        let command = match effect {
            PhysicalPublicationEffect::RemoveArtifact => {
                let permit = permit.ok_or(PhysicalRootPublicationWorkFailure::Command(
                    crate::physical_runtime::PhysicalExecutorCommandDenial::RetirementRemovalRequiresClaim,
                ))?;
                PhysicalExecutorCommand::retirement_removal(work, permit)
            }
            _ => PhysicalExecutorCommand::publication_effect(work, effect),
        }
        .map_err(PhysicalRootPublicationWorkFailure::Command)?;
        self.execution
            .execute_physical_work(command)
            .map_err(PhysicalRootPublicationWorkFailure::PreEffect)
            .map(|outcome| outcome.into_settled())
    }

    fn admit_record_work(
        &self,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
    ) -> Result<
        crate::physical_runtime::ResourceAdmittedPhysicalWork,
        PhysicalRootPublicationWorkFailure,
    > {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalRootPublicationWorkFailure::RuntimeReleased)?;
        let scope = match effect {
            PhysicalPublicationEffect::RemoveArtifact => {
                PhysicalWorkScope::artifact_removal(artifact)
            }
            PhysicalPublicationEffect::SynchronizeArtifact
            | PhysicalPublicationEffect::SynchronizeArtifactParent
            | PhysicalPublicationEffect::ReplaceCatalog
            | PhysicalPublicationEffect::SynchronizeRecordFamily => {
                PhysicalWorkScope::artifact(artifact)
            }
        };
        let request = PhysicalMutationWorkRequest::publication(
            scope,
            self.record
                .mutation_basis(crate::physical_runtime::record_serving::RecordPublicationStage::NamespaceSynchronization),
            self.record.security(),
            ArtifactRangeWriteDurabilityRequirement::FileDataSynchronization,
        )
        .map_err(PhysicalRootPublicationWorkFailure::SubmissionDenied)?;
        let receipt = match runtime
            .submission
            .mutation_submission()
            .submit(request)
            .into_raw()
        {
            TransitionOutcome::Success(receipt) => receipt,
            TransitionOutcome::Denied(denial) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionDenied(denial))
            }
            TransitionOutcome::Deferred(deferred) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionDeferred(
                    deferred,
                ))
            }
            TransitionOutcome::Stale(stale) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionStale(stale))
            }
            TransitionOutcome::RebindRequired(rebind) => match rebind {},
            TransitionOutcome::Failed(failure) => {
                return Err(PhysicalRootPublicationWorkFailure::SubmissionFailed(
                    failure,
                ))
            }
        };
        let admitted = PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        )
        .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        let ready = runtime
            .readiness
            .request(admitted)
            .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(PhysicalRootPublicationWorkFailure::PreEffect)?;
        self.dispatch
            .admit(ready, PhysicalDispatchRoute::RecordWrite)
            .map_err(PhysicalRootPublicationWorkFailure::Dispatch)
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn certification_public_removal_rejected(
        &self,
        artifact: RecordArtifactFile,
    ) -> Result<bool, PhysicalRootPublicationWorkFailure> {
        let work = self.admit_record_work(artifact, PhysicalPublicationEffect::RemoveArtifact)?;
        Ok(PhysicalExecutorCommand::publication_effect(
            work,
            PhysicalPublicationEffect::RemoveArtifact,
        )
        .is_err())
    }
}
