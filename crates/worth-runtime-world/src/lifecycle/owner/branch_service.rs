use std::sync::Arc;

use crate::branch::{
    ProductBranchHeadProtection, ProductBranchName, ProductBranchObservation,
    ProductBranchReferenceCell, ProductBranchReferenceSnapshot, ProductBranchRetirementReport,
    RuntimeWorldBranchAdmissionDenial, RuntimeWorldBranchRetirementDenial,
};
use crate::identity::{
    ProductBranchIdentity, ProductBranchIncarnation, ProductBranchReferenceGeneration,
};

use super::super::ports::{RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchCreationRequest};
use super::RuntimeWorldOwnerRoot;

mod archive;
mod creation;
mod creation_forks;
mod durable_creation;
mod exact_history;
mod history;
mod home_program_binding;
mod identity_issuance;
#[cfg(test)]
mod install_control;
mod memory_creation;
mod merge_base;
mod navigation;
mod observation;
mod original_publication;
mod port;
mod readmission;
mod recovered_creation;
mod recovered_signal_fork;
mod reference_policy;
pub(crate) use durable_creation::WorldDurableCreationCustody;
mod native_creation_source;
mod native_fork_denial;
mod retained_source;
mod retirement;
mod root_adoption;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn branch_service_is_available(&self) -> bool {
        if !self.owner_is_present()
            || self
                .state
                .branches
                .root_recovery_required
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return false;
        }
        let bootstrap = self
            .state
            .bootstrap
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !matches!(*bootstrap, super::RuntimeWorldBootstrapState::Performed) {
            return false;
        }
        self.state
            .close
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .state()
            == super::super::close::RuntimeWorldCloseState::Open
    }

    /// Name a source head's admission before any charge. A source whose
    /// branch holds no occurrence is `RetiredBranch`, the answer
    /// `observe_product_branch` gives for the same branch; a source whose
    /// branch carries another head, or another occurrence of the same name,
    /// is `StaleSourceHead`. Every creation route names a source this way.
    pub(super) fn admit_source_head(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<(), RuntimeWorldBranchAdmissionDenial> {
        self.owner_identity()
            .admit_branch_authority(expected.owner_identity())?;
        let cell = self
            .state
            .branches
            .branch_cell(expected.branch_identity())
            .ok_or(RuntimeWorldBranchAdmissionDenial::RetiredBranch)?;
        if cell.is_retired_or_retiring() {
            return Err(RuntimeWorldBranchAdmissionDenial::RetiredBranch);
        }
        if expected
            .mismatch_against_snapshot(&cell.atomic_snapshot())
            .is_some()
        {
            return Err(RuntimeWorldBranchAdmissionDenial::StaleSourceHead);
        }
        Ok(())
    }

    fn create_reused_branch(
        &self,
        source: ProductBranchObservation,
        name: ProductBranchName,
        purpose: crate::branch::ProductBranchPurpose,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial> {
        // The reference cell is the only authority for a head. A source the
        // cell has moved past, or no longer holds, is refused here before any
        // capacity is charged, and refused again under the cell's own guard
        // at installation, so a publication between the two cannot install a
        // child from a head that is no longer current. A current source is
        // reused as the exact commit the caller observed, which that
        // observation keeps alive in history.
        self.admit_source_head(&source)?;
        let generation = fork_generation(&source)?;
        let observation_capacity = self
            .state
            .retention
            .reserve_observation()
            .map_err(map_retention_denial)?;
        let commit = source.snapshot().shared_commit();
        // Reuse moves no owner, but it does install a product reference, and
        // close drains those. Holding an operation reservation across the
        // installation is what makes close wait for it instead of draining
        // underneath it.
        let operation = self
            .reserve_creation_operation()
            .map_err(|()| RuntimeWorldBranchAdmissionDenial::OwnerUnavailable)?;

        let reservation = self
            .state
            .branches
            .reserve_branch(self.owner_identity(), name.clone())
            .map_err(map_registry_denial)?;
        let (branch, lifecycle) = self
            .issue_branch_identities(name)
            .map_err(|_| RuntimeWorldBranchAdmissionDenial::IdentityExhausted)?;
        let (cell, snapshot) =
            self.issue_reused_head(branch.clone(), lifecycle, generation, Arc::clone(&commit))?;
        let observation = self.issue_reused_observation(snapshot, commit, observation_capacity)?;
        // The reused reference holds its source's branch: same contributions.
        let admitted = crate::head_move::admit_head_move(
            self.state.head_moves.get(),
            &crate::head_move::planned_fork_head_move(&source, None),
        )
        .map_err(|_| RuntimeWorldBranchAdmissionDenial::CrossBranchRefused)?;

        #[cfg(test)]
        install_control::pause_before_source_guarded_install(self.owner_identity());
        reservation
            .install_from_source(
                &source,
                branch,
                lifecycle,
                &mut Some(cell.with_purpose(purpose)),
                cancellation,
                &admitted,
            )
            .map_err(|failure| map_source_install_denial(failure.denial))?;
        admitted.published();
        drop(operation);
        Ok(observation)
    }

    fn issue_reused_head(
        &self,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        generation: ProductBranchReferenceGeneration,
        commit: Arc<crate::history::CompositeRuntimeWorldCommit>,
    ) -> Result<
        (ProductBranchReferenceCell, ProductBranchReferenceSnapshot),
        RuntimeWorldBranchAdmissionDenial,
    > {
        let product_head = self
            .state
            .retention
            .issue_product_head(commit.basis())
            .map_err(map_retention_denial)?;
        let product_history = self
            .state
            .history
            .protect_product_head(commit.as_ref())
            .map_err(|_| RuntimeWorldBranchAdmissionDenial::CapacityExhausted)?;
        let snapshot = ProductBranchReferenceSnapshot::owner_issued(
            self.owner_identity(),
            branch.clone(),
            lifecycle,
            generation,
            Arc::clone(&commit),
        )
        .map_err(|_| RuntimeWorldBranchAdmissionDenial::OwnerUnavailable)?;
        let protection = ProductBranchHeadProtection::bootstrap_issued(
            snapshot.clone(),
            product_head,
            product_history,
        )
        .map_err(|_| RuntimeWorldBranchAdmissionDenial::OwnerUnavailable)?;
        let cell = ProductBranchReferenceCell::new(protection)
            .map_err(|_| RuntimeWorldBranchAdmissionDenial::OwnerUnavailable)?;
        Ok((cell, snapshot))
    }

    pub(in crate::lifecycle) fn issue_reused_observation(
        &self,
        snapshot: ProductBranchReferenceSnapshot,
        commit: Arc<crate::history::CompositeRuntimeWorldCommit>,
        observation_capacity: crate::retention::ReservedObservationCapacity,
    ) -> Result<ProductBranchObservation, RuntimeWorldBranchAdmissionDenial> {
        let observation_components = self
            .state
            .retention
            .issue_reserved_observation(commit.as_ref(), observation_capacity)
            .map_err(map_retention_denial)?;
        let observation_history = self
            .state
            .history
            .protect_explicit_commit(commit.as_ref())
            .map_err(|_| RuntimeWorldBranchAdmissionDenial::CapacityExhausted)?;
        let observation = ProductBranchObservation::owner_issued(
            snapshot,
            observation_components,
            observation_history,
        )
        .map_err(|_| RuntimeWorldBranchAdmissionDenial::OwnerUnavailable)?;
        Ok(observation)
    }
}

fn fork_generation(
    source: &ProductBranchObservation,
) -> Result<ProductBranchReferenceGeneration, RuntimeWorldBranchAdmissionDenial> {
    source
        .reference_generation()
        .advance()
        .map_err(|_| RuntimeWorldBranchAdmissionDenial::IdentityExhausted)
}

fn map_registry_denial(
    denial: crate::branch::registry::ProductBranchRegistryDenial,
) -> RuntimeWorldBranchAdmissionDenial {
    use crate::branch::registry::ProductBranchRegistryDenial;

    match denial {
        ProductBranchRegistryDenial::ForeignOwner => {
            RuntimeWorldBranchAdmissionDenial::ForeignOwner
        }
        ProductBranchRegistryDenial::CapacityExhausted => {
            RuntimeWorldBranchAdmissionDenial::CapacityExhausted
        }
        ProductBranchRegistryDenial::AlreadyInstalled
        | ProductBranchRegistryDenial::AlreadyRetired
        | ProductBranchRegistryDenial::ReservationMissing
        | ProductBranchRegistryDenial::IdentityMismatch
        | ProductBranchRegistryDenial::BranchAlreadyInstalled
        | ProductBranchRegistryDenial::Protection(_)
        | ProductBranchRegistryDenial::LifecycleAlreadyInstalled => {
            RuntimeWorldBranchAdmissionDenial::OwnerUnavailable
        }
        ProductBranchRegistryDenial::NameAlreadyReserved
        | ProductBranchRegistryDenial::NameAlreadyInstalled => {
            RuntimeWorldBranchAdmissionDenial::DuplicateName
        }
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Admits a fork before any component owner forks.
    /// Judges the fork a creation plans before any owner forks, so a refusal
    /// has no effect. The judgment is not held while owners fork: the
    /// creation is admitted again right before its branch publishes.
    pub(super) fn precheck_fork(
        &self,
        source: &ProductBranchObservation,
        intent: &crate::branch::ProductBranchCreationIntent,
    ) -> Result<crate::head_move::WorldHeadMove, RuntimeWorldBranchAdmissionDenial> {
        let plans = intent
            .plans()
            .ok_or(RuntimeWorldBranchAdmissionDenial::PlansOmitted)?;
        let head_move =
            crate::head_move::planned_fork_head_move(source, plans.relational().fork_target());
        drop(self.admit_planned_fork(&head_move)?);
        Ok(head_move)
    }

    pub(super) fn admit_planned_fork(
        &self,
        head_move: &crate::head_move::WorldHeadMove,
    ) -> Result<crate::head_move::HeadMoveAdmission, RuntimeWorldBranchAdmissionDenial> {
        crate::head_move::admit_head_move(self.state.head_moves.get(), head_move)
            .map_err(|_| RuntimeWorldBranchAdmissionDenial::CrossBranchRefused)
    }
}

fn map_source_install_denial(
    denial: crate::branch::registry::ProductBranchSourceInstallDenial,
) -> RuntimeWorldBranchAdmissionDenial {
    use crate::branch::registry::ProductBranchSourceInstallDenial;

    match denial {
        ProductBranchSourceInstallDenial::Cancelled => {
            RuntimeWorldBranchAdmissionDenial::CancelledBeforeEffect
        }
        ProductBranchSourceInstallDenial::Registry(denial) => map_registry_denial(denial),
        ProductBranchSourceInstallDenial::SourceRetired => {
            RuntimeWorldBranchAdmissionDenial::RetiredBranch
        }
        ProductBranchSourceInstallDenial::SourceDisplaced(_) => {
            RuntimeWorldBranchAdmissionDenial::StaleSourceHead
        }
    }
}

fn map_retention_denial(
    denial: crate::retention::RetentionObligationDenial,
) -> RuntimeWorldBranchAdmissionDenial {
    use crate::retention::RetentionObligationDenial;

    match denial {
        RetentionObligationDenial::LeaseIdentityExhausted => {
            RuntimeWorldBranchAdmissionDenial::IdentityExhausted
        }
        RetentionObligationDenial::ForeignOwner { .. }
        | RetentionObligationDenial::Relational(_)
        | RetentionObligationDenial::Signal(_)
        | RetentionObligationDenial::OwnerOperationPanicked => {
            RuntimeWorldBranchAdmissionDenial::OwnerUnavailable
        }
        RetentionObligationDenial::ObservationCapacityExhausted
        | RetentionObligationDenial::HistoryDependency(_)
        | RetentionObligationDenial::InvalidComponentPair
        | RetentionObligationDenial::UniquePinCapacityExhausted { .. }
        | RetentionObligationDenial::InFlightAcquisitionCapacityExhausted { .. }
        | RetentionObligationDenial::DependencyCountExhausted => {
            RuntimeWorldBranchAdmissionDenial::CapacityExhausted
        }
    }
}

fn map_observation_denial(
    denial: crate::branch::ProductBranchReferenceObservationFailure,
) -> RuntimeWorldBranchAdmissionDenial {
    use crate::branch::ProductBranchReferenceObservationFailure;

    match denial {
        ProductBranchReferenceObservationFailure::Retired => {
            RuntimeWorldBranchAdmissionDenial::RetiredBranch
        }
        ProductBranchReferenceObservationFailure::HistoryProtection(_)
        | ProductBranchReferenceObservationFailure::Retention(_)
        | ProductBranchReferenceObservationFailure::ObservationBinding(_) => {
            RuntimeWorldBranchAdmissionDenial::CapacityExhausted
        }
    }
}

#[cfg(test)]
#[path = "../../branch/retirement_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "branch_service_contract_tests.rs"]
mod contract_tests;

#[cfg(test)]
mod currentness_pair_tests;

#[cfg(test)]
mod reference_description_tests;
