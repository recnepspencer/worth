//! Descriptive correspondence never grants a live source or delivery witness.
use super::WorthQueryApplicationCommitReceipt;
use crate::domain_computation::primary_graph::WorthQueryRecoveredApplicationCommitReceipt;
use worth_foundational::facade::RecordedProductBranchReference;
impl WorthQueryApplicationCommitReceipt {
    pub fn matches_recorded_original(
        &self,
        recorded: &WorthQueryRecoveredApplicationCommitReceipt,
    ) -> bool {
        self.committed_product_publication().corresponds_to_recorded(recorded)
            && self
                .committed_changes
                .matches_recorded_semantic_result(recorded.semantic_result())
            && self.commit_reference() == recorded.commit_reference()
            && self.idempotency_binding().key_identity() == recorded.idempotency_key_identity()
            && self.outcome_identity() == Some(recorded.outcome_identity())
            && self.emitted_effect_count() == recorded.emitted_effect_count()
            && self.recorded_output_settlement() == recorded.exact_output_settlement()
    }
}

impl super::super::WorthQueryCommittedProductPublication {
    pub(crate) fn corresponds_to_recorded(
        &self,
        recorded: &WorthQueryRecoveredApplicationCommitReceipt,
    ) -> bool {
        let same_head = match recorded.new_product_head() {
            RecordedProductBranchReference::Home(head) => {
                self.product_branch().owner_identity().durable() == Some(head.branch().owner())
                    && self.product_branch().name().as_str() == head.branch().name()
                    && self.product_incarnation().ordinal() == head.incarnation().ordinal()
                    && self.product_generation().get() == head.generation().get()
                    && self.composite_commit().ordinal() == head.selected_commit().ordinal()
            }
            RecordedProductBranchReference::Memory(head) => {
                self
                    .product_branch()
                    .owner_identity()
                    .durable()
                    .is_none()
                    && self.product_branch().owner_identity().get() == head.owner()
                    && self.product_branch().name().as_str() == head.branch()
                    && self.product_incarnation().ordinal() == head.incarnation()
                    && self.product_generation().get() == head.generation()
                    && self.composite_commit().ordinal() == head.selected_commit()
            }
        };
        same_head
            && self.publication_attempt().ordinal() == recorded.attempt_identity().ordinal()
            && self.relational_commit() == recorded.commit_reference()
    }
}
