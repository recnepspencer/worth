//! One owner resolution of all genuinely admitted prefix meanings.
use worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use super::*;
use super::super::pending_application_publication::WorthQueryPendingApplicationIdempotency;
use crate::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use crate::domain_computation::primary_graph::application_attempt::authored_resolution_purpose::AuthoredEnvelopeResolutionPurpose;
use crate::domain_computation::primary_graph::application_attempt::idempotency::envelope_candidates::EnvelopeCandidates;
impl WorthQueryPrimaryGraphProvider {
    pub fn resolve_envelope_idempotency_at_product(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidates: &EnvelopeCandidates<'_>,
        product: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
        purpose: AuthoredEnvelopeResolutionPurpose,
        retired: &mut PredicatePreparationRetirement,
    ) -> Result<
        WorthQueryProviderIdempotencyResolution,
        WorthQueryProviderIdempotencyResolutionDenial,
    > {
        let binding = candidates.first();
        self.application_attempt_work.observe_retained_resolution();
        if let Some(resolution) = self.resolve_recovered_envelope_idempotency(
            &WorthQueryProductIdempotencyAffinity::from_observation(product.observation()),
            candidates,
        )? {
            return Ok(resolution);
        }

        let layout = self.graph.layout_ref().provider_idempotency().clone();
        let product_affinity =
            WorthQueryProductIdempotencyAffinity::from_observation(product.observation());
        match self.resolve_unpublished_envelope_idempotency(&product_affinity, candidates)? {
            Some(WorthQueryProviderIdempotencyResolution::PreparationBusy) => {
                return Err(WorthQueryProviderIdempotencyResolutionDenial::PreparationBusy)
            }
            Some(
                resolution @ (WorthQueryProviderIdempotencyResolution::PreparationPending {
                    ..
                }
                | WorthQueryProviderIdempotencyResolution::Drift
                | WorthQueryProviderIdempotencyResolution::ReleasedOriginal(_)),
            ) => return Ok(resolution),
            None
            | Some(
                WorthQueryProviderIdempotencyResolution::Absent
                | WorthQueryProviderIdempotencyResolution::Readmitted(_)
                | WorthQueryProviderIdempotencyResolution::RecoveredUnpublished { .. }
                | WorthQueryProviderIdempotencyResolution::Unpublished,
            ) => {}
        }
        self.graph.with_runtime(execution, |runtime| {
            if binding.correction_identity().is_some()
                && self
                    .inspect_pending_correction_idempotency(binding.key_identity())
                    .is_some_and(|recorded| recorded != binding)
            {
                return Ok(WorthQueryProviderIdempotencyResolution::Drift);
            }
            if let Some(pending) = self.inspect_pending_application_idempotency(
                product.observation().lifecycle_incarnation(),
            ) {
                if let Some(recorded) = pending.binding() {
                    if recorded.key_identity() == binding.key_identity() {
                        if !candidates.matches(recorded)? {
                            return Ok(WorthQueryProviderIdempotencyResolution::Drift);
                        }
                    } else if recorded.correction_identity().is_some() {
                        return Err(WorthQueryProviderIdempotencyResolutionDenial::PreparationBusy);
                    }
                }
                if matches!(pending, WorthQueryPendingApplicationIdempotency::Reserved(_)) {
                    return Err(WorthQueryProviderIdempotencyResolutionDenial::PreparationBusy);
                }
                if purpose == AuthoredEnvelopeResolutionPurpose::ResolveOnly {
                    return Err(WorthQueryProviderIdempotencyResolutionDenial::Unavailable);
                }
            }
            if purpose == AuthoredEnvelopeResolutionPurpose::Execute {
                self.resume_pending_application_publication(
                    execution,
                    runtime,
                    product.observation().lifecycle_incarnation(),
                    retired,
                )
                .map_err(pending_publication_denial)?;
            }
            // Concurrent requests can have admitted the same earlier head.
            // Under the branch lane, locate the key in the SAME live occurrence's
            // current owner selection, then read its immutable original source.
            let selected = super::observe_selected_idempotency_branch(product)?;
            let basis = selected.basis().relational_basis();
            if let Some(resolution) =
                self.resolve_unpublished_envelope_idempotency(&product_affinity, candidates)?
            {
                return Ok(resolution);
            }
            let resolution = self.read_current_idempotency_at_basis(
                execution,
                runtime,
                &layout,
                basis,
                |snapshot| {
                    resolve_at_snapshot(
                        execution, self, runtime, snapshot, &layout, product, candidates,
                    )
                },
            )?;
            if purpose == AuthoredEnvelopeResolutionPurpose::Execute
                && let WorthQueryProviderIdempotencyResolution::Readmitted(receipt) = &resolution
            {
                runtime
                    .repair_pending_publication_settlement(receipt.commit_reference().commit_id)
                    .map_err(|_| WorthQueryProviderIdempotencyResolutionDenial::Unavailable)?;
            }
            Ok(resolution)
        })
    }
}
