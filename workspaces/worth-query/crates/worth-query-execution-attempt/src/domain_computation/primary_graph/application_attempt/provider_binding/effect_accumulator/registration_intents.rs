//! Append registration records without replacing the sealed producer program.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    WorthQueryApplicationCommitOutcomeIdentity, WorthQueryApplicationIdempotencyBinding,
};
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;
use worth_query_execution_kernel::facade::{contribute_records, CommitRecordContributor};

impl WorthQueryRegisteredProviderEffects {
    pub(in super::super) fn append_inbound_completion(&mut self, marker: MutationIntent) {
        self.batch.intents.push(marker);
    }

    /// Bound receipt and contributed records share the original writer batch.
    pub(in super::super) fn bind_registration_intents(
        mut self,
        provider: &WorthQueryPrimaryGraphProvider,
        product: &worth_runtime_world::facade::ProductBranchObservation,
        emitted_effect_count: u64,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        outcome_identity: WorthQueryApplicationCommitOutcomeIdentity,
        contributor: &mut impl CommitRecordContributor,
    ) -> Result<Self, &'static str> {
        let has_output_settlement = self.output_binding_type().is_some();
        // The stage's body joins the envelope's one receipt writer. It does
        // not insert another record under the shared domain key (D1620).
        if idempotency.authored_stage_identity().is_none() {
            let (batch, receipt) = provider.bind_application_idempotency_intent(
                self.batch,
                idempotency,
                outcome_identity,
                emitted_effect_count,
                self.mutation_partition,
                product,
                has_output_settlement,
                self.blob_promotion.as_ref(),
            );
            self.batch = batch;
            self.receipt_appendix = Some(receipt);
        }
        self.batch = contribute_records(self.batch, self.mutation_partition, contributor)
            .map_err(|_| "external-effect correlation derivation failed")?;
        Ok(self)
    }
}
