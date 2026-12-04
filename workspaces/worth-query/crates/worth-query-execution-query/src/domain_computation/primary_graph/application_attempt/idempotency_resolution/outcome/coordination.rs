use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn envelope_resolution(
        &self,
        resolution: WorthQueryProviderIdempotencyResolution,
        product: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    ) -> Result<
        WorthQueryApplicationIdempotencyResolution,
        WorthQueryApplicationIdempotencyResolutionDenial,
    > {
        use WorthQueryApplicationIdempotencyResolution as Outcome;
        use WorthQueryProviderIdempotencyResolution as Owner;
        Ok(match resolution {
            Owner::Readmitted(receipt) => Outcome::RecoveredCommitted(receipt),
            Owner::ReleasedOriginal(original) => Outcome::ReleasedOriginal(original),
            Owner::Absent => Outcome::Unseen,
            Owner::Drift => Outcome::IntentDrift,
            Owner::RecoveredUnpublished { handle } => Outcome::ProductUnpublished(
                self.primary_provider.recovered_unpublished_application(product, handle)
                    .map_err(|_| WorthQueryApplicationIdempotencyResolutionDenial::provider_unavailable())?
            ),
            Owner::PreparationPending { handle, stage } => Outcome::ProductPreparationPending(
                self.pending_preparation_resolution(handle, stage)
            ),
            Owner::PreparationBusy => return Err(WorthQueryApplicationIdempotencyResolutionDenial::from_provider(
                worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial::PreparationBusy
            )),
            Owner::Unpublished => return Err(WorthQueryApplicationIdempotencyResolutionDenial::provider_unavailable()),
        })
    }
}
