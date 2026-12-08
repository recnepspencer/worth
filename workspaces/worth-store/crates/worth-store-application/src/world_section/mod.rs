//! The Home's private World adapter. Only World decodes owner payloads.
pub use readmission::{ApplicationHomeProgrammeHandoffDenial, DirectorySignalOverlay};
mod attachment;
pub(crate) mod checkpoint;
mod close;
mod definition;
mod head_move_follower;
mod history_reference_key;
#[cfg(test)]
pub(crate) use history_reference_key::blind_occurrence;
pub(crate) mod native_selection;
pub(crate) use close::{HomeBridgeCloseCustody, RetiredHomeBridgeComposition};
pub use close::{WorldHomeClosePosture, WorldHomeCloseRefused, WorldSealedApplicationHome};
pub use definition::{ApplicationHomeWorldDefinition, ApplicationWorldDefinition};
mod ports;
mod publication;
mod publication_fate;
mod publication_task;
mod staging;
pub use ports::ApplicationWorldPorts;
pub(crate) use publication_task::WorldPublications;
mod query_journal;
mod query_root;
mod readmission;
pub(crate) use attachment::ApplicationHomeBridgeComposition;
pub(crate) use attachment::UnclaimedWorldSlot;
pub use query_root::ApplicationHomeQueryRootDenial;
pub(crate) use readmission::signal_overlay_head;
#[cfg(test)]
pub(crate) use readmission::tests::attach_world;
pub use readmission::{readmit_query_world, ApplicationHomeQueryCompositionDenial};
pub use readmission::{readmit_world, WorldHomeReadmissionRefused, WorldReadmittedApplicationHome};
pub use readmission::{ApplicationHomeOwnerAdmissionRefused, NoPendingApplicationHomeTransition};
mod transition_compilation_basis;
pub use transition_compilation_basis::ApplicationHomeTransitionCompilationBasis;
mod transition_planning_request;
pub use readmission::{
    ApplicationHomeProgramTransitionResumption, ApplicationHomeTransitionBindingStageDenial,
    ApplicationHomeTransitionFinishDenial, ApplicationHomeTransitionResumptionDenial,
};
use std::sync::Arc;
pub use transition_planning_request::{
    ApplicationHomeTransitionPlanningRequest, ApplicationHomeTransitionPlanningRequestDenial,
    ApplicationHomeTransitionResumeRequired, ResumedApplicationHomeTransitionPlanning,
};
use worth_runtime_world::facade::WorldDurableHomeBinding;
use worth_store::physical_runtime::{AdmittedRecordPlacementPolicy, ServingPhysicalRuntime};
pub(crate) struct ApplicationWorldMedium {
    serving: std::sync::Mutex<Option<Arc<ServingPhysicalRuntime>>>,
    _funding: Option<worth_execution::ExecutionMemoryReservation>,
    binding: WorldDurableHomeBinding,
    placement: AdmittedRecordPlacementPolicy,
    publications: Arc<WorldPublications>,
    checkpoint: std::sync::Weak<crate::checkpoint::owner::HomeCheckpointOwner>,
    history_reference_key: history_reference_key::HistoryReferenceKeyCache,
    staged: Arc<staging::WorldStagedSubjects>,
}
impl ApplicationWorldMedium {
    /// The attached serving runtime. The lock is held only to clone the
    /// share, never across I/O; `Unavailable` once the Home retired it.
    fn serving(
        &self,
    ) -> Result<Arc<ServingPhysicalRuntime>, worth_runtime_world::facade::WorldDurableMediumDenial>
    {
        self.serving
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .cloned()
            .ok_or(worth_runtime_world::facade::WorldDurableMediumDenial::Unavailable)
    }
}
impl std::fmt::Debug for ApplicationWorldMedium {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApplicationWorldMedium")
            .field("binding", &self.binding)
            .finish_non_exhaustive()
    }
}
impl worth_runtime_world::facade::RuntimeWorldDurableMedium for ApplicationWorldMedium {
    fn binding(&self) -> &WorldDurableHomeBinding {
        &self.binding
    }
    fn blind_history_occurrence(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        commit: worth_foundational::facade::DurableCompositeCommitIdentity,
    ) -> Result<[u8; 32], worth_runtime_world::facade::WorldDurableMediumDenial> {
        history_reference_key::blind(self, request, commit)
    }
    fn retire_for_home(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), worth_runtime_world::facade::WorldDurableMediumDenial> {
        use worth_runtime_world::facade::WorldDurableMediumDenial as Denial;
        let mut serving = self.serving.lock().unwrap_or_else(|p| p.into_inner());
        if serving.is_none() {
            return Ok(());
        }
        request.consult().map_err(Denial::Request)?;
        // This private adapter is stopped only by the actual Home's World
        // retirement, before its borrowed Native/physical keepers retire.
        // The same original Serving allocation remains owned by that Home.
        let original = serving.take().expect("same active medium share");
        drop(serving);
        drop(original);
        Ok(())
    }
    fn publication_task_posture(&self) -> worth_runtime_world::facade::WorldPublicationTaskPosture {
        // A subject staged for the Home's next WAL member is not yet durable;
        // the member that carries it settles it.
        if self.staged.unsettled() {
            return worth_runtime_world::facade::WorldPublicationTaskPosture::Busy;
        }
        self.publications.posture()
    }
    fn capture_checkpoint_source(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Box<dyn worth_runtime_world::facade::WorldCheckpointReadSource>,
        worth_runtime_world::facade::WorldDurableMediumDenial,
    > {
        checkpoint::capture(self, request)
    }
    fn advance_publication(
        &self,
        subject: &worth_runtime_world::facade::WorldDurableArtifact,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> worth_runtime_world::facade::WorldPublicationObservation {
        if let Some(observation) = staging::observe(self, subject) {
            return observation;
        }
        publication::publish(self, subject, execution)
    }
    fn stage_publication(
        &self,
        subject: &worth_runtime_world::facade::WorldDurableArtifact,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> worth_runtime_world::facade::WorldPublicationObservation {
        staging::stage(self, subject, execution)
    }
    fn withdraw_staged_publication(
        &self,
        subject: &worth_runtime_world::facade::WorldDurableArtifact,
    ) -> bool {
        staging::withdraw(self, subject)
    }
    fn scope_occurrence_follower(
        &self,
        follower: Arc<dyn worth_runtime_world::facade::WorldOccurrenceFollower>,
    ) -> Option<worth_runtime_world::facade::WorldOccurrenceFollowerScope> {
        staging::scope_follower(self, follower)
    }
    fn scope_head_move_follower(
        &self,
        journal: worth_foundational::facade::WorldDurableJournal,
        follower: Arc<dyn worth_runtime_world::facade::WorldHeadMoveFollower>,
    ) -> Option<worth_runtime_world::facade::HeadMoveFollowerScope> {
        head_move_follower::scope(self, journal, follower)
    }
    fn requires_occurrence_follower(&self) -> bool {
        self.serving()
            .is_ok_and(|serving| serving.requires_successor_root_pin())
    }
}

pub use readmission::{
    prepare_query_home_source, readmit_query_signal, PreparedQueryHomeSource,
    SignalReadmittedApplicationHome,
};
