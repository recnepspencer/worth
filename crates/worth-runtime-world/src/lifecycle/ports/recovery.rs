use super::*;
use crate::history::HistoryReclamationDenial;

/// Shared internal seam for retained owner effects. Recovery never fabricates
/// a product commit or promotes a partial record to performed publication.
pub(crate) trait RuntimeWorldRecoveryService:
    crate::lifecycle::availability::RuntimeWorldAvailability
{
    fn owner_identity(&self) -> crate::identity::RuntimeWorldOwnerIdentity;
    fn retained_commits(
        &self,
        candidates: &[crate::identity::CompositeCommitIdentity],
    ) -> Vec<crate::identity::CompositeCommitIdentity>;
    fn retire_changed_history_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<crate::identity::CompositeCommitIdentity>, HistoryReclamationDenial>;
    fn retire_changed_history_after_mutation_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<crate::identity::CompositeCommitIdentity>, HistoryReclamationDenial>;
    fn retire_unprotected_history_with_request(
        &self,
        keep: &crate::identity::CompositeCommitIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<crate::identity::CompositeCommitIdentity>, HistoryReclamationDenial>;
    fn retain_external_history_ordinals(&self, ordinals: &[u64]);
    fn release_external_history_ordinals(&self, ordinals: &[u64]);
    fn release_retired_branch_history_with_request(
        &self,
        from: &crate::identity::CompositeCommitIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<crate::history::RetiredBranchHistoryRelease, HistoryReclamationDenial>;
    fn inspect_recovered_effects(
        &self,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<
        crate::recovery::WorldRecoveredUnpublishedEffects,
        crate::recovery::RuntimeWorldRecoveryDenial,
    >;
    fn continue_recovered_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effects: crate::recovery::WorldRecoveredUnpublishedEffects,
    ) -> crate::recovery::WorldRecoveredContinuationOutcome;
    fn release_recovered_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effects: crate::recovery::WorldRecoveredUnpublishedEffects,
    ) -> crate::recovery::WorldRecoveredReleaseOutcome;
    fn prepare_settled_relational_adoption(
        &self,
        effects: &ProductUnpublishedOwnerEffects,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Result<
        crate::publication::PreparedCompositePublicationWithoutSignal,
        crate::recovery::RuntimeWorldSettledRelationalAdoptionDenial,
    >;

    fn inspect_effects(
        &self,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<ProductUnpublishedOwnerEffects, crate::recovery::RuntimeWorldRecoveryDenial>;
    fn reclaim_expected(
        &self,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<crate::branch::ProductBranchObservation, crate::recovery::RuntimeWorldRecoveryDenial>;
    fn release_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
        minimum_age_ticks: u64,
        native: Option<worth_relational::facade::durability::ObservedRelationalMemoryCommit>,
    ) -> Result<crate::recovery::WorldReleasedEffects, crate::recovery::RuntimeWorldRecoveryDenial>;
    fn released_original_page(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        after: Option<&crate::identity::ProductUnpublishedOwnerEffectsIdentity>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<
        crate::recovery::WorldReleasedOriginalPage,
        crate::durability::WorldDurableMediumDenial,
    >;
    fn continue_effects(
        &self,
        effects: ProductUnpublishedOwnerEffects,
    ) -> Result<RecoveryContinuationContract, crate::recovery::RuntimeWorldRecoveryDenial>;
    fn recover_performed(
        &self,
        identity: &crate::identity::CompositeCommitIdentity,
    ) -> Result<
        crate::publication::PerformedCompositePublication,
        crate::recovery::PerformedPublicationRecoveryDenial,
    >;
}
