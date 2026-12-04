use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;
use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

use worth_query_installation::facade::ApplicationSchema;

use super::{
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationCommitReceipt,
    WorthQueryApplicationEffectProgram, WorthQueryApplicationIdempotencyBinding,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationReadObservation, WorthQueryPrimaryGraphApplicationRuntime,
};

/// The fresh performed carrier exists only for a publication that reserved it.
/// An idempotent replay remains descriptive and cannot create a new lease.
pub enum WorthQueryApplicationRetainedCommitOutcome {
    Committed {
        receipt: WorthQueryApplicationCommitReceipt,
        retained: Arc<WorthQueryApplicationReadObservation>,
    },
    Other(WorthQueryApplicationCommitOutcome),
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Retains the committed observation inside the caller's advancement.
    #[doc(hidden)]
    pub fn compare_and_commit_application_retained_in_advancement<Operation, Input, Scope>(
        &self,

        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationRetainedCommitOutcome
    where
        Operation: 'static,
        Input: Clone + Send + Sync + 'static,
    {
        let outcome = self.compare_and_commit_application_in_advancement(
            phase,
            program.with_client_observation(),
            idempotency,
            allocation_policy,
        );
        self.retained_commit_outcome(outcome)
    }

    pub fn retained_commit_outcome(
        &self,
        outcome: WorthQueryApplicationCommitOutcome,
    ) -> WorthQueryApplicationRetainedCommitOutcome {
        let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
            return WorthQueryApplicationRetainedCommitOutcome::Other(outcome);
        };
        let publication = receipt.committed_product_publication();
        let observation = publication
            .take_client_observation()
            .expect("opt-in publication reserved its exact successor observation before effects");
        assert_eq!(observation.branch_identity(), publication.product_branch());
        assert_eq!(
            observation.selected_commit(),
            publication.composite_commit()
        );
        let retained = WorthQueryApplicationReadObservation::from_product(
            self,
            crate::basis::WorthQueryProductObservationLease::from_observation(observation),
        );
        WorthQueryApplicationRetainedCommitOutcome::Committed { receipt, retained }
    }
}
