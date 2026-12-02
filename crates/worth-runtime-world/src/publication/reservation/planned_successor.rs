use crate::branch::ProductBranchObservation;
use crate::identity::{
    CompositeCommitIdentity, CompositePublicationAttemptIdentity, ProductBranchIncarnation,
    ProductBranchReferenceGeneration,
};
use crate::recovery::ProductUnpublishedRecoveryHandle;
use std::sync::Arc;
use worth_proof::ReferenceMoveDecision;

/// The successor address reserved by this exact World attempt. It describes
/// where a performed product movement will land; it cannot perform one.
#[derive(Debug, Clone)]
pub struct PlannedProductReferenceSuccessor {
    attempt: CompositePublicationAttemptIdentity,
    recovery: ProductUnpublishedRecoveryHandle,
    occurrence: ProductBranchIncarnation,
    generation: ProductBranchReferenceGeneration,
    settlement: Option<Arc<SettlementMerge>>,
}

#[derive(Debug)]
struct SettlementMerge {
    decision: ReferenceMoveDecision,
    target: CompositeCommitIdentity,
    source: CompositeCommitIdentity,
}

impl PlannedProductReferenceSuccessor {
    pub(in crate::publication) fn from_expected(
        attempt: CompositePublicationAttemptIdentity,
        expected: &ProductBranchObservation,
        recovery: ProductUnpublishedRecoveryHandle,
    ) -> Self {
        Self {
            attempt,
            recovery,
            occurrence: expected.lifecycle_incarnation(),
            generation: expected
                .reference_generation()
                .advance()
                .expect("World validates successor generation before reservation"),
            settlement: expected.move_decision().and_then(|decision| {
                Some(Arc::new(SettlementMerge {
                    decision: *decision,
                    target: expected.selected_commit().clone(),
                    source: expected.settlement_merge_source(decision)?.clone(),
                }))
            }),
        }
    }

    /// Whether World reserved this successor for the exact admitted settlement.
    pub fn matches_settlement(
        &self,
        decision: &ReferenceMoveDecision,
        target: &CompositeCommitIdentity,
        source: &CompositeCommitIdentity,
    ) -> bool {
        self.settlement.as_ref().is_some_and(|merge| {
            &merge.decision == decision && &merge.target == target && &merge.source == source
        })
    }

    pub fn attempt_identity(&self) -> &CompositePublicationAttemptIdentity {
        &self.attempt
    }

    pub fn recovery_handle(&self) -> &ProductUnpublishedRecoveryHandle {
        &self.recovery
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
