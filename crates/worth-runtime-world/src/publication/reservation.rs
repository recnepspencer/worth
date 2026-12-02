use crate::branch::ProductBranchObservation;
use crate::identity::CompositePublicationAttemptIdentity;
use crate::identity::{ProductBranchIncarnation, ProductBranchReferenceGeneration};
use crate::lifecycle::RuntimeWorldInstant;

use super::{
    CompositeAttemptProgress, CompositePublicationCostCounters, LoweredOwnerComponentPlan,
    NoEffectCompositePublication, OwnerExecutionSettlement,
};

#[path = "reservation/capacities.rs"]
mod capacities;

pub(crate) use capacities::{ReservedAttemptCapacities, ReservedAttemptCapacityInputs};

/// Component calls have one fixed order. A current-read condition guards only
/// Native's prepared memory cutover; no guard spans preparation, owning cleanup,
/// settlement or the subsequent Signal call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositePublicationOrder {
    RelationalThenSignal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositeAttemptCancellationPosture {
    Open,
    CancellationObserved,
}

/// The successor address reserved by this exact World attempt. It describes
/// where a performed product movement will land; it cannot perform one.
#[derive(Debug, Clone)]
pub struct PlannedProductReferenceSuccessor {
    attempt: CompositePublicationAttemptIdentity,
    occurrence: ProductBranchIncarnation,
    generation: ProductBranchReferenceGeneration,
}

impl PlannedProductReferenceSuccessor {
    pub(super) fn from_expected(
        attempt: CompositePublicationAttemptIdentity,
        expected: &ProductBranchObservation,
    ) -> Self {
        Self {
            attempt,
            occurrence: expected.lifecycle_incarnation(),
            generation: expected
                .reference_generation()
                .advance()
                .expect("World validates successor generation before reservation"),
        }
    }

    pub fn attempt_identity(&self) -> &CompositePublicationAttemptIdentity {
        &self.attempt
    }

    pub fn occurrence(&self) -> ProductBranchIncarnation {
        self.occurrence
    }

    pub fn generation(&self) -> ProductBranchReferenceGeneration {
        self.generation
    }

    pub fn matches_performed_head(&self, head: &ProductBranchObservation) -> bool {
        self.occurrence == head.lifecycle_incarnation()
            && self.generation == head.reference_generation()
    }
}

/// Reserved, attempt-affine state between lowering and owner execution. All
/// capacity fields are live owner-issued reservations; no copied limit can
/// authorize the later phases.
#[must_use = "a reserved publication attempt must be executed or cleaned up"]
pub struct ReservedCompositePublicationAttempt {
    identity: CompositePublicationAttemptIdentity,
    expected_head: ProductBranchObservation,
    planned_successor: PlannedProductReferenceSuccessor,
    predecessor_basis: crate::basis::AdmittedCompositeRuntimeWorldBasis,
    plan: LoweredOwnerComponentPlan,
    custody: super::ActiveAttemptCustody,
    cancellation: CompositeAttemptCancellationPosture,
    deadline: Option<RuntimeWorldInstant>,
    order: CompositePublicationOrder,
    progress: std::sync::Arc<CompositeAttemptProgress>,
    counters: CompositePublicationCostCounters,
}

impl std::fmt::Debug for ReservedCompositePublicationAttempt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReservedCompositePublicationAttempt")
            .field("identity", &self.identity)
            .field("expected_head", &self.expected_head)
            .field("cancellation", &self.cancellation)
            .field("deadline", &self.deadline)
            .field("order", &self.order)
            .field("progress", &self.progress)
            .field("counters", &self.counters)
            .finish_non_exhaustive()
    }
}

impl ReservedCompositePublicationAttempt {
    pub(crate) fn reserved_commit_identity(&self) -> crate::identity::CompositeCommitIdentity {
        self.custody.reserved_commit_identity()
    }

    pub(crate) fn durable_association(
        &self,
    ) -> Option<worth_foundational::facade::CompositeAttemptAssociation> {
        self.custody.durable_association()
    }

    pub(crate) fn has_durable_open(&self) -> bool {
        self.custody.has_durable_open()
    }
    pub(crate) fn custody_mut(&mut self) -> &mut super::ActiveAttemptCustody {
        &mut self.custody
    }

    pub(crate) fn durable_open(
        &self,
    ) -> Option<std::sync::Arc<crate::durability::WorldDurableOpenCustody>> {
        self.custody.durable_open()
    }

    pub(crate) fn retain_open_after_refusal(
        self,
        cause: super::NoEffectCause,
    ) -> crate::recovery::ProductUnpublishedOwnerEffects {
        self.custody.retain_open_after_refusal(cause)
    }
    pub(crate) fn retain_open(self) -> crate::recovery::ProductUnpublishedOwnerEffects {
        self.custody.retain_open()
    }
    pub(crate) fn retain_conditional_definition_custody(
        &mut self,
        custody: std::sync::Arc<super::ConditionalDefinitionAttemptCustody>,
    ) {
        self.custody.retain_conditional_definition_custody(custody);
    }
    pub(crate) fn reserve_conditional_definition_custody(
        &mut self,
    ) -> std::sync::Arc<super::ConditionalDefinitionAttemptCustody> {
        self.custody.reserve_conditional_definition_custody()
    }

    pub(crate) fn conditional_definition_custody(
        &mut self,
    ) -> Option<std::sync::Arc<super::ConditionalDefinitionAttemptCustody>> {
        self.custody.conditional_definition_custody()
    }

    pub(crate) fn new(
        identity: CompositePublicationAttemptIdentity,
        expected_head: ProductBranchObservation,
        predecessor_basis: crate::basis::AdmittedCompositeRuntimeWorldBasis,
        plan: LoweredOwnerComponentPlan,
        capacities: ReservedAttemptCapacities,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Self {
        let custody = super::ActiveAttemptCustody::register(
            identity.clone(),
            expected_head.clone(),
            deadline,
            capacities,
        );
        Self::from_open(
            identity,
            expected_head,
            predecessor_basis,
            plan,
            custody,
            deadline,
        )
    }

    pub(crate) fn from_open(
        identity: CompositePublicationAttemptIdentity,
        expected_head: ProductBranchObservation,
        predecessor_basis: crate::basis::AdmittedCompositeRuntimeWorldBasis,
        plan: LoweredOwnerComponentPlan,
        custody: super::ActiveAttemptCustody,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Self {
        let planned_successor =
            PlannedProductReferenceSuccessor::from_expected(identity.clone(), &expected_head);
        let progress = custody.progress();
        Self {
            identity,
            expected_head,
            planned_successor,
            predecessor_basis,
            plan,
            custody,
            cancellation: CompositeAttemptCancellationPosture::Open,
            deadline,
            order: CompositePublicationOrder::RelationalThenSignal,
            progress,
            counters: {
                let mut costs = CompositePublicationCostCounters::zero();
                costs.record_history_slot_reserved();
                costs
            },
        }
    }

    pub fn expected_head(&self) -> &ProductBranchObservation {
        &self.expected_head
    }

    pub fn planned_successor(&self) -> &PlannedProductReferenceSuccessor {
        &self.planned_successor
    }

    pub fn predecessor_basis(&self) -> &crate::basis::AdmittedCompositeRuntimeWorldBasis {
        &self.predecessor_basis
    }

    pub fn plan(&self) -> &LoweredOwnerComponentPlan {
        &self.plan
    }

    pub fn deadline(&self) -> Option<RuntimeWorldInstant> {
        self.deadline
    }

    #[cfg(test)]
    pub fn order(&self) -> CompositePublicationOrder {
        self.order
    }

    pub fn progress(&self) -> &CompositeAttemptProgress {
        &self.progress
    }

    pub(crate) fn unpublished_recovery_handle(
        &self,
    ) -> crate::recovery::ProductUnpublishedRecoveryHandle {
        self.custody.unpublished_recovery_handle()
    }

    pub(crate) fn record_progress(&mut self, progress: &CompositeAttemptProgress) {
        self.progress = self.custody.record_progress(progress.retained_image());
    }

    /// Preserve only the genuine Native occurrence before any later owner work
    /// or caller unwind can abandon this attempt.
    pub(crate) fn record_relational_performed(
        &mut self,
        performed: &worth_relational::facade::mvcc::PerformedRelationalCommit,
    ) -> (
        worth_relational::facade::history::RelationalCommitIdentity,
        worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    ) {
        let identity = performed.commit_identity();
        let successor = performed.next_basis().clone();
        self.record_progress(&CompositeAttemptProgress::new(
            super::RelationalAttemptProgress::settlement_required(
                identity.clone(),
                successor.clone(),
            ),
            super::SignalAttemptProgress::untouched(),
        ));
        (identity, successor)
    }

    /// Structural counters are initialized when the attempt is reserved, before
    /// the first owner effect, so a caller can read an honest zeroed scope.
    #[cfg(test)]
    pub fn counters(&self) -> &CompositePublicationCostCounters {
        &self.counters
    }

    pub(crate) fn counters_mut(&mut self) -> &mut CompositePublicationCostCounters {
        &mut self.counters
    }

    #[cfg(test)]
    pub fn cancellation_posture(&self) -> CompositeAttemptCancellationPosture {
        self.cancellation
    }

    pub(crate) fn observe_cancellation(&mut self) {
        self.cancellation = CompositeAttemptCancellationPosture::CancellationObserved;
    }

    pub(crate) fn original_publication_envelope(
        &self,
    ) -> Option<&std::sync::Arc<crate::history::CanonicalPublicationEnvelope>> {
        self.custody.original_publication_envelope()
    }

    pub(crate) fn begin_owner_execution(&mut self) {
        self.custody.begin_owner_execution();
    }

    pub(crate) fn take_relational_candidate(
        &mut self,
    ) -> Option<worth_relational::facade::mvcc::PreparedRelationalCommitCandidate> {
        self.plan.take_relational_candidate()
    }

    pub(crate) fn take_settled_relational_adoption(
        &mut self,
    ) -> Option<super::SettledRelationalPublicationAdoption> {
        self.plan.take_settled_relational_adoption()
    }

    /// Consume a still-pre-effect reservation into the only no-effect
    /// cancellation terminal. Dropping the attempt releases every capacity.
    pub fn cancel(self) -> NoEffectCompositePublication {
        assert_eq!(
            self.progress.owner_effect_count(),
            0,
            "only a pre-effect phase can cancel as no-effect"
        );
        NoEffectCompositePublication::new(
            super::NoEffectCause::CancelledBeforeEffect,
            Some(self.expected_head),
        )
    }

    pub(crate) fn settle(mut self, progress: CompositeAttemptProgress) -> OwnerExecutionSettlement {
        self.record_progress(&progress);
        self.custody.begin_publication();
        OwnerExecutionSettlement::new(self, progress)
    }

    pub(crate) fn settle_with_successor_basis(
        mut self,
        progress: CompositeAttemptProgress,
        successor_basis: crate::basis::AdmittedCompositeRuntimeWorldBasis,
    ) -> OwnerExecutionSettlement {
        self.record_progress(&progress);
        self.custody.record_successor(successor_basis.clone());
        self.custody.begin_publication();
        OwnerExecutionSettlement::with_successor_basis(self, progress, successor_basis)
    }

    pub(crate) fn into_parts(self) -> ReservedPublicationAttemptParts {
        ReservedPublicationAttemptParts {
            identity: self.identity,
            expected_head: self.expected_head,
            plan: self.plan,
            custody: self.custody,
            cancellation: self.cancellation,
            deadline: self.deadline,
            counters: self.counters,
        }
    }
}

/// The exact linear contents of a consumed publication attempt. Every field is
/// a live owner-issued reservation or the evidence bound to one.
pub(crate) struct ReservedPublicationAttemptParts {
    pub(crate) identity: CompositePublicationAttemptIdentity,
    pub(crate) expected_head: ProductBranchObservation,
    pub(crate) plan: LoweredOwnerComponentPlan,
    pub(crate) custody: super::ActiveAttemptCustody,
    pub(crate) cancellation: CompositeAttemptCancellationPosture,
    pub(crate) deadline: Option<RuntimeWorldInstant>,
    pub(crate) counters: CompositePublicationCostCounters,
}

mod creation;
pub(crate) use creation::{ReservedBranchCreationAttempt, ReservedBranchCreationInputs};
