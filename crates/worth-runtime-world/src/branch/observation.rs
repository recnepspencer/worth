use std::sync::{Arc, OnceLock};

use crate::basis::AdmittedCompositeRuntimeWorldBasis;
use crate::history::ExplicitCommitHistoryProtectionObligation;
use crate::identity::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
    ProductBranchReferenceGeneration, RuntimeWorldOwnerIdentity,
};
use crate::retention::ObservationRetentionObligation;

use super::reference_snapshot::ProductBranchReferenceSnapshot;

/// Complete product-head observation used by every compare-and-publish
/// operation. A single reference snapshot supplies the commit and basis;
/// its obligation owns both exact component claims and explicit history
/// protection for that same commit occurrence.
#[derive(Debug)]
pub struct ProductBranchObservation {
    snapshot: Arc<ProductBranchReferenceSnapshot>,
    obligation: Arc<ProductBranchObservationObligation>,
    pub(super) movement: super::movement::ProductBranchMovement,
}

impl Clone for ProductBranchObservation {
    fn clone(&self) -> Self {
        Self {
            snapshot: Arc::clone(&self.snapshot),
            obligation: Arc::clone(&self.obligation),
            movement: self.movement.clone(),
        }
    }
}

impl PartialEq for ProductBranchObservation {
    fn eq(&self, other: &Self) -> bool {
        self.owner_identity() == other.owner_identity()
            && self.branch_identity() == other.branch_identity()
            && self.lifecycle_incarnation() == other.lifecycle_incarnation()
            && self.reference_generation() == other.reference_generation()
            && self.selected_commit() == other.selected_commit()
            && self.basis() == other.basis()
    }
}

impl Eq for ProductBranchObservation {}

/// Cloned observations share one coherent pair of exact component and History
/// obligations. Cloning this wrapper acquires neither authority again.
#[derive(Debug)]
pub(crate) struct ProductBranchObservationObligation {
    _components: ObservationRetentionObligation,
    history: OnceLock<ExplicitCommitHistoryProtectionObligation>,
}

impl ProductBranchObservationObligation {
    fn owner_issued(
        components: ObservationRetentionObligation,
        history: ExplicitCommitHistoryProtectionObligation,
    ) -> Self {
        // This local OnceLock has never escaped or been set; set is its first
        // operation, so construction guarantees an empty slot.
        let initialized = OnceLock::new();
        initialized
            .set(history)
            .expect("a new observation obligation has no history protection");
        Self {
            _components: components,
            history: initialized,
        }
    }
}

/// All heap-backed observation custody prepared before the product reference
/// moves. Finalization installs the exact successor's history protection and
/// performs no allocation or owner call inside the branch critical section.
#[derive(Debug)]
// Not Clone: its private observation remains inside this owner until finalize
// consumes self. The factory leaves history empty, and no public observation
// or second finalizer can reach the Arc before that single consuming set.
pub(crate) struct PreparedProductBranchObservation {
    observation: ProductBranchObservation,
}

impl PreparedProductBranchObservation {
    pub(crate) fn finalize(
        self,
        history: ExplicitCommitHistoryProtectionObligation,
    ) -> ProductBranchObservation {
        assert!(history.matches_commit(self.observation.snapshot.commit()));
        assert_eq!(history.owner_identity(), self.observation.snapshot.owner());
        self.observation
            .obligation
            .history
            .set(history)
            .expect("prepared observation history finalizes exactly once");
        self.observation
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProductBranchObservationAuthorityDenial {
    ComponentCommitOrBasisMismatch,
    HistoryCommitOrOwnerMismatch,
}

pub(crate) struct ProductBranchObservationAdmissionFailure {
    denial: ProductBranchObservationAuthorityDenial,
    snapshot: ProductBranchReferenceSnapshot,
    components: ObservationRetentionObligation,
    history: ExplicitCommitHistoryProtectionObligation,
}

impl ProductBranchObservationAdmissionFailure {
    #[cfg(test)]
    pub(crate) const fn denial(&self) -> ProductBranchObservationAuthorityDenial {
        self.denial
    }

    #[cfg(test)]
    pub(crate) fn into_parts(
        self,
    ) -> (
        ProductBranchReferenceSnapshot,
        ObservationRetentionObligation,
        ExplicitCommitHistoryProtectionObligation,
    ) {
        (self.snapshot, self.components, self.history)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductBranchObservationMismatchAxis {
    OwnerIdentity,
    BranchIdentity,
    LifecycleIncarnation,
    ReferenceGeneration,
    SelectedCompositeCommit,
    CompositeBasis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductBranchObservationMismatch {
    axes: Vec<ProductBranchObservationMismatchAxis>,
}

impl ProductBranchObservationMismatch {
    pub fn axes(&self) -> &[ProductBranchObservationMismatchAxis] {
        &self.axes
    }

    fn between(
        expected: &ProductBranchReferenceSnapshot,
        observed: &ProductBranchReferenceSnapshot,
    ) -> Option<Self> {
        let mut axes = Vec::new();
        if expected.owner() != observed.owner() {
            axes.push(ProductBranchObservationMismatchAxis::OwnerIdentity);
        }
        if expected.branch() != observed.branch() {
            axes.push(ProductBranchObservationMismatchAxis::BranchIdentity);
        }
        if expected.lifecycle() != observed.lifecycle() {
            axes.push(ProductBranchObservationMismatchAxis::LifecycleIncarnation);
        }
        if expected.generation() != observed.generation() {
            axes.push(ProductBranchObservationMismatchAxis::ReferenceGeneration);
        }
        if expected.commit().identity() != observed.commit().identity() {
            axes.push(ProductBranchObservationMismatchAxis::SelectedCompositeCommit);
        }
        if crate::basis::compare_exact(expected.commit().basis(), observed.commit().basis())
            .is_err()
        {
            axes.push(ProductBranchObservationMismatchAxis::CompositeBasis);
        }
        (!axes.is_empty()).then_some(Self { axes })
    }
}

/// Why World could not admit the selected branch operation. Stale-source
/// variants require a new observation and admission; retired or unavailable
/// history requires the caller to choose an available branch or occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeWorldBranchAdmissionDenial {
    HomeCreationRequestRequired,
    MemoryCreationRequestRequired,
    ProgramSourceRequired,
    ForeignProgramSource,
    ProgramSourceMismatch,
    CancelledBeforeEffect,
    DeadlineBeforeEffect,
    OwnerUnavailable,
    ForeignOwner,
    StaleIncarnation,
    RetiredBranch,
    DuplicateName,
    CapacityExhausted,
    IdentityExhausted,
    /// A creation intent reached branch creation without the two explicit
    /// component postures a creation cell requires.
    PlansOmitted,
    /// Retained creation requires a genuine fork destination for both owners.
    UnsupportedRetainedSourcePlan,
    /// The installed owner-created component custody budget has no free slot
    /// for the fork this creation would perform.
    CustodyCapacityExhausted,
    /// The admitted source observation no longer matches the branch's current
    /// head, so the operation it was admitted for is answering about a product
    /// occurrence that has already moved on. Nothing was reserved or moved. A
    /// branch with no head at all is `RetiredBranch`, not this.
    StaleSourceHead,
    /// The component owner's freshly observed fork source no longer matches
    /// every shared exact axis of the admitted source basis, so forking it
    /// would silently create a branch from state the caller never observed.
    ForkSourceChanged,
    /// Native deliberately permits forks only from a published, nonempty source.
    EmptyNativeForkSource,
    /// A bounded history carrier did not contain the requested entry or had no
    /// owner-issued continuation for this product occurrence.
    HistoryEntryUnavailable,
}

impl ProductBranchObservation {
    pub(crate) fn begin_close_basis_retirement(
        &mut self,
    ) -> Result<crate::history::CompositeCommitRetirement, ()> {
        let snapshot = Arc::get_mut(&mut self.snapshot).ok_or(())?;
        Ok(snapshot.begin_home_retirement())
    }

    /// Disarm only this exclusive original observation. Inert allocation
    /// ownership stays here; independently cloned observations retain their veto.
    pub(crate) fn try_retire_for_close(&mut self) -> Result<(), ()> {
        let obligation = Arc::get_mut(&mut self.obligation).ok_or(())?;
        obligation._components.try_retire_shared_for_close()?;
        if let Some(history) = obligation.history.get_mut() {
            history.try_retire_for_close()?;
        }
        Ok(())
    }

    pub(crate) fn prepare_successor(
        snapshot: ProductBranchReferenceSnapshot,
        components: ObservationRetentionObligation,
    ) -> PreparedProductBranchObservation {
        assert!(
            components.matches_captured_head(snapshot.commit()),
            "prepared successor observation components must bind its exact head"
        );
        PreparedProductBranchObservation {
            observation: Self {
                snapshot: Arc::new(snapshot),
                obligation: Arc::new(ProductBranchObservationObligation {
                    _components: components,
                    history: OnceLock::new(),
                }),
                movement: Default::default(),
            },
        }
    }

    pub(crate) fn owner_issued(
        snapshot: ProductBranchReferenceSnapshot,
        components: ObservationRetentionObligation,
        history: ExplicitCommitHistoryProtectionObligation,
    ) -> Result<Self, ProductBranchObservationAdmissionFailure> {
        if !components.matches_captured_head(snapshot.commit()) {
            return Err(ProductBranchObservationAdmissionFailure {
                denial: ProductBranchObservationAuthorityDenial::ComponentCommitOrBasisMismatch,
                snapshot,
                components,
                history,
            });
        }
        if !history.matches_commit(snapshot.commit())
            || history.owner_identity() != snapshot.owner()
        {
            return Err(ProductBranchObservationAdmissionFailure {
                denial: ProductBranchObservationAuthorityDenial::HistoryCommitOrOwnerMismatch,
                snapshot,
                components,
                history,
            });
        }
        Ok(Self {
            snapshot: Arc::new(snapshot),
            obligation: Arc::new(ProductBranchObservationObligation::owner_issued(
                components, history,
            )),
            movement: Default::default(),
        })
    }

    pub(crate) fn fork_checkpoint_history(
        &self,
    ) -> Result<
        crate::retention::HistoryRetentionObligation,
        crate::retention::RetentionTransferDenial,
    > {
        self.obligation
            ._components
            .fork_history(self.snapshot.commit())
    }

    pub fn owner_identity(&self) -> RuntimeWorldOwnerIdentity {
        self.snapshot.owner()
    }

    pub fn branch_identity(&self) -> &ProductBranchIdentity {
        self.snapshot.branch()
    }

    pub fn lifecycle_incarnation(&self) -> ProductBranchIncarnation {
        self.snapshot.lifecycle()
    }

    pub fn reference_generation(&self) -> ProductBranchReferenceGeneration {
        self.snapshot.generation()
    }

    pub fn selected_commit(&self) -> &CompositeCommitIdentity {
        self.snapshot.commit().identity()
    }

    /// The topological generation of the selected commit.
    pub fn commit_generation(&self) -> u64 {
        self.snapshot.commit().generation()
    }

    /// The selected commit's first parent.
    pub fn parent_commit(&self) -> Option<&CompositeCommitIdentity> {
        self.snapshot.commit().parent().mainline()
    }

    /// Describe the exact retained product head in the durable World namespace.
    /// Memory owners have no durable namespace.
    pub fn durable_product_reference(
        &self,
    ) -> Result<
        Option<worth_foundational::facade::DurableProductBranchReference>,
        crate::durability::WorldDurableMediumDenial,
    > {
        if self.owner_identity().durable().is_none() {
            return Ok(None);
        }
        crate::durability::WorldHeadInput::from_observation(self)?
            .product_reference()
            .map(Some)
    }

    /// Original publication provenance of this retained product occurrence.
    /// This observation cannot issue or restart the recorded attempt.
    pub fn publication_attempt(
        &self,
    ) -> Option<&crate::identity::CompositePublicationAttemptIdentity> {
        match self.snapshot.commit().provenance() {
            crate::history::CompositeCommitProvenance::Bootstrap(_) => None,
            crate::history::CompositeCommitProvenance::Publication(attempt) => Some(attempt),
        }
    }

    pub fn basis(&self) -> &AdmittedCompositeRuntimeWorldBasis {
        self.snapshot.commit().basis()
    }

    pub(crate) fn snapshot(&self) -> &ProductBranchReferenceSnapshot {
        &self.snapshot
    }

    pub(crate) fn mismatch_against_snapshot(
        &self,
        observed: &ProductBranchReferenceSnapshot,
    ) -> Option<ProductBranchObservationMismatch> {
        ProductBranchObservationMismatch::between(self.snapshot(), observed)
    }

    pub fn compare(&self, observed: &Self) -> Result<(), ProductBranchObservationMismatch> {
        self.mismatch_against_snapshot(observed.snapshot())
            .map_or(Ok(()), Err)
    }
}

#[cfg(test)]
#[path = "observation_tests.rs"]
mod tests;

impl std::fmt::Debug for ProductBranchObservationAdmissionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductBranchObservationAdmissionFailure")
            .field("denial", &self.denial)
            .field("snapshot", &self.snapshot)
            .field("components", &self.components)
            .field("history", &self.history)
            .finish()
    }
}

mod denial_report;
