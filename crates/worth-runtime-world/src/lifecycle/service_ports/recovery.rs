use super::super::ports::RuntimeWorldRecoveryService;
use super::super::RuntimeWorldOwnerUnavailable;
use crate::history::HistoryReclamationDenial;
use crate::lifecycle::RuntimeWorldServiceDenial;
use std::sync::{Arc, Weak};

/// Weak access to the owning World's recovery service.
#[derive(Clone)]
pub struct RuntimeWorldRecoveryPort {
    owner: Weak<dyn RuntimeWorldRecoveryService + Send + Sync>,
}
impl RuntimeWorldRecoveryPort {
    pub fn owner_identity(
        &self,
    ) -> Result<crate::identity::RuntimeWorldOwnerIdentity, RuntimeWorldOwnerUnavailable> {
        Ok(self.service()?.owner_identity())
    }
    /// The retained subset of the supplied commits, in their given order.
    pub fn retained_commits(
        &self,
        candidates: &[crate::identity::CompositeCommitIdentity],
    ) -> Result<Vec<crate::identity::CompositeCommitIdentity>, HistoryReclamationDenial> {
        Ok(self
            .service()
            .map_err(HistoryReclamationDenial::OwnerUnavailable)?
            .retained_commits(candidates))
    }
    /// Automatically retires changed, unprotected history interiors throughout
    /// this owner. Unchanged protected history is not traversed. The owner
    /// returns only identities actually retired; their order is unspecified.
    /// A live head, held observation/receipt, forming child or unconsumed
    /// publication delivery remains protected. Component pins release outside
    /// the catalog lock. This is distinct from scoped ancestry traversal below.
    pub fn retire_changed_history_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Vec<crate::identity::CompositeCommitIdentity>,
        crate::history::HistoryReclamationDenial,
    > {
        self.service()
            .map_err(crate::history::HistoryReclamationDenial::OwnerUnavailable)?
            .retire_changed_history_with_request(execution)
    }
    /// The automatic retirement after a plain mutation's head move. On a
    /// durable medium it is deferred once: the next plain mutation retires
    /// these interiors in its own WAL member, and they stay ordinary readable
    /// history until then. A second call before that mutation retires at
    /// once. Returns what retired now, including retirements an earlier plain
    /// mutation completed since the last report.
    pub fn retire_changed_history_after_mutation_with_request(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Vec<crate::identity::CompositeCommitIdentity>,
        crate::history::HistoryReclamationDenial,
    > {
        self.service()
            .map_err(crate::history::HistoryReclamationDenial::OwnerUnavailable)?
            .retire_changed_history_after_mutation_with_request(execution)
    }
    /// Retires every commit behind `keep` that nothing protects: no product
    /// head, second child, observation, traversal, receipt or unconsumed
    /// delivery. The oldest kept commit becomes the history base, and a
    /// retired commit between kept ones is spliced out of the ancestry, so
    /// a traversal skips it and reports that it crossed retired history.
    /// Inspecting or continuing ancestry past the base fails closed. Returns
    /// the retired commits, oldest first.
    pub fn retire_unprotected_history_with_request(
        &self,
        keep: &crate::identity::CompositeCommitIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Vec<crate::identity::CompositeCommitIdentity>, HistoryReclamationDenial> {
        self.service()
            .map_err(HistoryReclamationDenial::OwnerUnavailable)?
            .retire_unprotected_history_with_request(keep, execution)
    }
    pub fn retain_external_history_ordinals(&self, ordinals: &[u64]) {
        if let Ok(service) = self.service() {
            service.retain_external_history_ordinals(ordinals);
        }
    }
    pub fn release_external_history_ordinals(&self, ordinals: &[u64]) {
        if let Ok(service) = self.service() {
            service.release_external_history_ordinals(ordinals);
        }
    }
    /// Releases the history a closed branch alone needed, from `from` (its
    /// retired head) toward the root, past its fork point into inherited
    /// history nothing live reaches. A commit a live product head or a live
    /// descendant reaches ends the release: that owner keeps the rest. A
    /// commit only a held read, receipt, forming child or unconsumed delivery
    /// needs is reported as the commit to resume from once it is let go.
    pub fn release_retired_branch_history_with_request(
        &self,
        from: &crate::identity::CompositeCommitIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<crate::history::RetiredBranchHistoryRelease, crate::history::HistoryReclamationDenial>
    {
        self.service()
            .map_err(crate::history::HistoryReclamationDenial::OwnerUnavailable)?
            .release_retired_branch_history_with_request(from, execution)
    }

    pub fn inspect_recovered_effects(
        &self,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<
        crate::recovery::WorldRecoveredUnpublishedEffects,
        crate::recovery::RuntimeWorldRecoveryDenial,
    > {
        self.service()?.inspect_recovered_effects(handle)
    }

    pub fn continue_recovered_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effects: crate::recovery::WorldRecoveredUnpublishedEffects,
    ) -> crate::recovery::WorldRecoveredContinuationOutcome {
        match self.service() {
            Ok(owner) => owner.continue_recovered_effects(execution, effects),
            Err(cause) => crate::recovery::WorldRecoveredContinuationOutcome::Refused {
                cause: crate::recovery::WorldRecoveredContinuationDenial::Admission(cause.into()),
                custody: effects,
            },
        }
    }
    pub fn release_recovered_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        effects: crate::recovery::WorldRecoveredUnpublishedEffects,
    ) -> crate::recovery::WorldRecoveredReleaseOutcome {
        match self.service() {
            Ok(owner) => owner.release_recovered_effects(execution, effects),
            Err(cause) => crate::recovery::WorldRecoveredReleaseOutcome::AdmissionRefused {
                cause: cause.into(),
                custody: effects,
            },
        }
    }
    pub fn prepare_settled_relational_adoption(
        &self,
        effects: &crate::recovery::ProductUnpublishedOwnerEffects,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
        deadline: Option<crate::lifecycle::RuntimeWorldInstant>,
    ) -> Result<
        crate::publication::PreparedCompositePublicationWithoutSignal,
        crate::recovery::RuntimeWorldSettledRelationalAdoptionDenial,
    > {
        self.service()
            .map_err(|unavailable| {
                crate::recovery::RuntimeWorldSettledRelationalAdoptionDenial::Recovery(
                    unavailable.into(),
                )
            })?
            .prepare_settled_relational_adoption(effects, cancellation, deadline)
    }

    pub(in crate::lifecycle) fn new(
        owner: Weak<dyn RuntimeWorldRecoveryService + Send + Sync>,
    ) -> Self {
        Self { owner }
    }
    fn service(
        &self,
    ) -> Result<Arc<dyn RuntimeWorldRecoveryService + Send + Sync>, RuntimeWorldOwnerUnavailable>
    {
        let service = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !service.is_available() {
            return Err(RuntimeWorldOwnerUnavailable::new());
        }
        Ok(service)
    }
    pub fn inspect_effects(
        &self,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<
        crate::recovery::ProductUnpublishedOwnerEffects,
        crate::recovery::RuntimeWorldRecoveryDenial,
    > {
        self.service()?.inspect_effects(handle)
    }
    pub fn inspect_effects_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<
        crate::recovery::ProductUnpublishedOwnerEffects,
        crate::recovery::RuntimeWorldRecoveryRequestDenial,
    > {
        use crate::recovery::RuntimeWorldRecoveryRequestDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        self.inspect_effects(handle).map_err(Denial::Recovery)
    }

    /// Reclaim the expected source retained by this exact recovery row.
    /// On reopen callers obtain a fresh handle from the recovered catalog.
    /// This observation does not consume the row or grant continuation.
    pub fn reclaim_expected(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
    ) -> Result<
        crate::branch::ProductBranchObservation,
        crate::recovery::RuntimeWorldRecoveryRequestDenial,
    > {
        use crate::recovery::{
            RuntimeWorldRecoveryDenial, RuntimeWorldRecoveryRequestDenial as Denial,
        };
        request.consult().map_err(Denial::Request)?;
        self.service()
            .map_err(|cause| Denial::Recovery(RuntimeWorldRecoveryDenial::OwnerUnavailable(cause)))?
            .reclaim_expected(handle)
            .map_err(Denial::Recovery)
    }
    pub fn release_effects(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &crate::recovery::ProductUnpublishedRecoveryHandle,
        minimum_age_ticks: u64,
        native: Option<worth_relational::facade::durability::ObservedRelationalMemoryCommit>,
    ) -> Result<crate::recovery::WorldReleasedEffects, crate::recovery::RuntimeWorldRecoveryDenial>
    {
        self.service()?
            .release_effects(execution, handle, minimum_age_ticks, native)
    }
    pub fn released_original_page(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        after: Option<&crate::identity::ProductUnpublishedOwnerEffectsIdentity>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<
        crate::recovery::WorldReleasedOriginalPage,
        crate::durability::WorldDurableMediumDenial,
    > {
        self.service()
            .map_err(|_| crate::durability::WorldDurableMediumDenial::Unavailable)?
            .released_original_page(execution, after, maximum)
    }
    pub fn continue_effects(
        &self,
        effects: crate::recovery::ProductUnpublishedOwnerEffects,
    ) -> Result<
        crate::recovery::RecoveryContinuationContract,
        crate::recovery::RuntimeWorldRecoveryDenial,
    > {
        self.service()?.continue_effects(effects)
    }
    pub fn continue_effects_with_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        effects: crate::recovery::ProductUnpublishedOwnerEffects,
    ) -> Result<
        crate::recovery::RecoveryContinuationContract,
        crate::recovery::RuntimeWorldRecoveryRequestDenial,
    > {
        use crate::recovery::RuntimeWorldRecoveryRequestDenial as Denial;
        request.consult().map_err(Denial::Request)?;
        self.continue_effects(effects).map_err(Denial::Recovery)
    }
    pub fn recover_performed(
        &self,
        identity: &crate::identity::CompositeCommitIdentity,
    ) -> Result<
        crate::publication::PerformedCompositePublication,
        RuntimeWorldServiceDenial<crate::recovery::PerformedPublicationRecoveryDenial>,
    > {
        self.service()?
            .recover_performed(identity)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }
}
