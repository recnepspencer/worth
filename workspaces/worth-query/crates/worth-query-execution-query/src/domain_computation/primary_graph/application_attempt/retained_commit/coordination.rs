use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_installation::facade::ApplicationSchema;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn retained_commit_outcome(
        &self,
        outcome: WorthQueryApplicationCommitOutcome,
    ) -> WorthQueryApplicationRetainedCommitOutcome {
        let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
            return WorthQueryApplicationRetainedCommitOutcome::Other(outcome);
        };
        let publication = receipt.committed_product_publication();
        let observation = publication.take_client_observation().filter(|observation| {
            observation.branch_identity() == publication.product_branch()
                && observation.selected_commit() == publication.composite_commit()
        });
        let Some(observation) = observation else {
            return WorthQueryApplicationRetainedCommitOutcome::Other(
                WorthQueryApplicationCommitOutcome::Committed(receipt),
            );
        };
        let retained = WorthQueryApplicationReadObservation::from_product(
            self,
            crate::basis::WorthQueryProductObservationLease::from_observation(observation),
        );
        WorthQueryApplicationRetainedCommitOutcome::Committed { receipt, retained }
    }
}
