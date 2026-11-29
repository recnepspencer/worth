use crate::branch::ProductBranchObservation;

use super::RuntimeWorldOwnerRoot;

#[derive(Debug)]
pub enum RuntimeWorldOwnedAsyncRequestAdmissionDenial {
    StaleIncarnation,
    OwnerUnavailable,
    DurablePublicationRequired,
    ForeignOwner,
    RelationalSourceMismatch,
    NoCommittedSource,
    Bridge(worth_runtime_bridge::facade::BridgeAsyncRequestIdentityRejection),
}

#[derive(Debug)]
pub enum RuntimeWorldOwnedAsyncManagedRevalidationDenial {
    StaleIncarnation,
    OwnerUnavailable,
    DurablePublicationRequired,
    ForeignOwner,
    RelationalSourceMismatch,
    NoCommittedSource,
    Bridge(worth_runtime_bridge::facade::BridgeOwnedAsyncManagedDenial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeWorldOwnedAsyncProductValidationDenial {
    StaleIncarnation,
    ForeignOwner,
    RelationalSourceMismatch,
    NoCommittedSource,
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(crate) fn advance_owned_async_source_clock(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
        coordinate: u64,
    ) -> Result<
        worth_signal::facade::TemporalClockAdvanceSummary,
        RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        let truth = self
            .validate_owned_async_product(observation, relational_source)
            .map_err(request_product_denial)?;
        bridge
            .advance_owned_async_source_clock(
                declaration,
                observation.basis().signal_basis(),
                truth,
                coordinate,
            )
            .map_err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::Bridge)
    }

    pub(crate) fn advance_released_owned_async_stale_after(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
        released: &mut worth_runtime_bridge::facade::BridgeOwnedAsyncReleasedResource,
        coordinate: u64,
    ) -> Result<
        Option<worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission>,
        RuntimeWorldOwnedAsyncManagedRevalidationDenial,
    > {
        let truth = self
            .validate_owned_async_product(observation, relational_source)
            .map_err(managed_revalidation_product_denial)?;
        bridge
            .advance_released_owned_async_stale_after(
                declaration,
                observation.basis().signal_basis(),
                truth,
                released,
                coordinate,
            )
            .map_err(RuntimeWorldOwnedAsyncManagedRevalidationDenial::Bridge)
    }

    pub(crate) fn revalidate_managed_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        request: &mut worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRevalidation,
        RuntimeWorldOwnedAsyncManagedRevalidationDenial,
    > {
        let truth = self
            .validate_owned_async_product(observation, relational_source)
            .map_err(managed_revalidation_product_denial)?;
        if self.state.durable.is_some() {
            bridge
                .require_process_local_owned_async_owner(request)
                .map_err(RuntimeWorldOwnedAsyncManagedRevalidationDenial::Bridge)?;
        }
        bridge
            .revalidate_managed_owned_async_request(
                request,
                observation.basis().signal_basis(),
                truth,
            )
            .map_err(RuntimeWorldOwnedAsyncManagedRevalidationDenial::Bridge)
    }

    pub(crate) fn admit_managed_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
        dependencies: &[worth_relational::facade::identity::EntityId],
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        let truth_basis = self
            .validate_owned_async_product(observation, relational_source)
            .map_err(request_product_denial)?;
        if self.state.durable.is_some() {
            bridge
                .require_process_local_owned_async_declaration(declaration)
                .map_err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::Bridge)?;
        }
        bridge
            .admit_managed_owned_async_request_identity(
                declaration,
                observation.basis().signal_basis(),
                truth_basis.with_dependency_entities(dependencies.iter().copied()),
            )
            .map_err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::Bridge)
    }

    pub(crate) fn admit_unqueued_owned_async_request(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        if self.state.durable.is_some() {
            return Err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::DurablePublicationRequired);
        }

        let truth = self
            .validate_owned_async_product(observation, relational_source)
            .map_err(request_product_denial)?;
        bridge
            .admit_unqueued_owned_async_request_identity(
                declaration,
                observation.basis().signal_basis(),
                truth,
            )
            .map_err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::Bridge)
    }

    /// Selects the genuinely observed head snapshot without claiming a commit
    /// or fresh currentness. The committed entrance remains separate.
    pub(crate) fn admit_unqueued_owned_async_request_at_branch_head(
        &self,
        bridge: &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
        declaration: &worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeOwnedAsyncManagedRequestAdmission,
        RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    > {
        if self.state.durable.is_some() {
            return Err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::DurablePublicationRequired);
        }

        self.require_owned_async_source(observation, relational_source)
            .map_err(request_product_denial)?;
        let relational = observation.basis().relational_basis().observation();
        let truth = worth_runtime_bridge::facade::BridgeAsyncRequestTruthViewBasis::branch_head(
            worth_runtime_bridge::facade::TruthBranchIdentity::relational(
                relational.identity().branch_id().clone(),
            ),
            *relational_source.snapshot_identity(),
        );
        bridge
            .admit_unqueued_owned_async_request_identity(
                declaration,
                observation.basis().signal_basis(),
                truth,
            )
            .map_err(RuntimeWorldOwnedAsyncRequestAdmissionDenial::Bridge)
    }

    fn validate_owned_async_product(
        &self,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeAsyncRequestTruthViewBasis,
        RuntimeWorldOwnedAsyncProductValidationDenial,
    > {
        self.require_owned_async_source(observation, relational_source)?;
        let relational = observation.basis().relational_basis().observation();
        let commit = relational
            .commit_id()
            .ok_or(RuntimeWorldOwnedAsyncProductValidationDenial::NoCommittedSource)?;
        Ok(
            worth_runtime_bridge::facade::BridgeAsyncRequestTruthViewBasis::authoritative(
                worth_runtime_bridge::facade::TruthBranchIdentity::relational(
                    relational.identity().branch_id().clone(),
                ),
                worth_runtime_bridge::facade::TruthCommitIdentity::relational(commit),
                *relational_source.snapshot_identity(),
            ),
        )
    }

    fn require_owned_async_source(
        &self,
        observation: &ProductBranchObservation,
        relational_source: &worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Result<(), RuntimeWorldOwnedAsyncProductValidationDenial> {
        match self
            .owner_identity()
            .admit_incarnation(observation.owner_identity())
        {
            Err(worth_proof::HomeIncarnationDenial::StaleIncarnation) => {
                return Err(RuntimeWorldOwnedAsyncProductValidationDenial::StaleIncarnation)
            }
            Err(worth_proof::HomeIncarnationDenial::ForeignHome) | Ok(()) => {}
        }
        if observation.owner_identity() != self.owner_identity() {
            return Err(RuntimeWorldOwnedAsyncProductValidationDenial::ForeignOwner);
        }
        if !relational_source.admits_basis(observation.basis().relational_basis()) {
            return Err(RuntimeWorldOwnedAsyncProductValidationDenial::RelationalSourceMismatch);
        }
        Ok(())
    }
}

fn request_product_denial(
    denial: RuntimeWorldOwnedAsyncProductValidationDenial,
) -> RuntimeWorldOwnedAsyncRequestAdmissionDenial {
    match denial {
        RuntimeWorldOwnedAsyncProductValidationDenial::StaleIncarnation => {
            RuntimeWorldOwnedAsyncRequestAdmissionDenial::StaleIncarnation
        }
        RuntimeWorldOwnedAsyncProductValidationDenial::ForeignOwner => {
            RuntimeWorldOwnedAsyncRequestAdmissionDenial::ForeignOwner
        }
        RuntimeWorldOwnedAsyncProductValidationDenial::RelationalSourceMismatch => {
            RuntimeWorldOwnedAsyncRequestAdmissionDenial::RelationalSourceMismatch
        }
        RuntimeWorldOwnedAsyncProductValidationDenial::NoCommittedSource => {
            RuntimeWorldOwnedAsyncRequestAdmissionDenial::NoCommittedSource
        }
    }
}

fn managed_revalidation_product_denial(
    cause: RuntimeWorldOwnedAsyncProductValidationDenial,
) -> RuntimeWorldOwnedAsyncManagedRevalidationDenial {
    use RuntimeWorldOwnedAsyncManagedRevalidationDenial as Denial;
    use RuntimeWorldOwnedAsyncProductValidationDenial as Cause;
    match cause {
        Cause::StaleIncarnation => Denial::StaleIncarnation,
        Cause::ForeignOwner => Denial::ForeignOwner,
        Cause::RelationalSourceMismatch => Denial::RelationalSourceMismatch,
        Cause::NoCommittedSource => Denial::NoCommittedSource,
    }
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::WithFreshAuthority;

crate::denial_report::world_denial_report!(RuntimeWorldOwnedAsyncRequestAdmissionDenial, "owned_async_request", {
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The owned async request belongs to a stale World incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World owner is unavailable for the owned async request.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::DurablePublicationRequired => (
        "durable_publication_required",
        "The owned async request requires a durable World publication.",
        (InvalidInput, CorrectInput)
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The owned async request belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::RelationalSourceMismatch => (
        "relational_source_mismatch",
        "The owned async request source disagrees with Relational evidence.",
        (Invariant, Escalate)
    ),
    Self::NoCommittedSource => (
        "no_committed_source",
        "The owned async request has no committed World source.",
        (NotFound, Final)
    ),
    Self::Bridge(cause) => (
        "bridge",
        "Bridge refused the owned async request.",
        (with crate::denial_report::async_request_posture(cause))
    ),
});

crate::denial_report::world_denial_report!(RuntimeWorldOwnedAsyncManagedRevalidationDenial, "owned_async_revalidation", {
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The owned async request belongs to a stale World incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World owner is unavailable for the owned async request.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::DurablePublicationRequired => (
        "durable_publication_required",
        "The owned async request requires a durable World publication.",
        (InvalidInput, CorrectInput)
    ),
    Self::ForeignOwner => (
        "foreign_owner",
        "The owned async request belongs to another World owner.",
        (Authorization, Reauthorize)
    ),
    Self::RelationalSourceMismatch => (
        "relational_source_mismatch",
        "The owned async request source disagrees with Relational evidence.",
        (Invariant, Escalate)
    ),
    Self::NoCommittedSource => (
        "no_committed_source",
        "The owned async request has no committed World source.",
        (NotFound, Final)
    ),
    Self::Bridge(cause) => (
        "bridge",
        "Bridge refused managed async revalidation.",
        (via crate::denial_report::managed_async(cause))
    ),
});
