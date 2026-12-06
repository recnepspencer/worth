//! Select the exact retained correspondence for the admitted output route.
use super::*;
use crate::domain_computation::primary_graph::output_lineage::current_output::retained_candidates::WorthQueryRetainedOutputCandidate;

impl<Schema: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn retained_lifecycle_candidates<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &WorthQueryObservedSource<FamilySourceQuery<Schema, Family>>,
        lifecycle_observation: &crate::basis::WorthQueryProductBranchReadIdentity,
        product: Option<&worth_runtime_world::facade::ProductBranchObservation>,
    ) -> Result<(Vec<WorthQueryRetainedOutputCandidate>, bool), WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let output_bindings = self.installed_producers.family_output_bindings::<Family>();
        // Lineage is registered by the admitted mutation scope, which the
        // Source expectation binds to the query scope. A projected row can
        // have a different root; that root still identifies the demand below.
        let lineage_scope = worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(source.model_root());
        let mut lineage = self
            .primary_provider
            .graph_ref()
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.record_recovered_output_candidates(
            None,
            source.partition_identity(),
            &source.checkpoint_identity().bytes(),
            lifecycle_observation,
            lineage_scope,
            &output_bindings,
            &mut lineage,
        )
        .map_err(|stop| selected_basis::selection_lookup_denial(stop, Family::IDENTITY))?;
        let graph = self.primary_provider.graph_ref();
        let publication = if let Some(product) = product {
            lineage
                .select_output_publication(
                    execution,
                    graph
                        .application_publication_ref()
                        .map(std::sync::Arc::as_ref),
                    graph.layout_ref(),
                    product.basis().relational_basis(),
                    Family::IDENTITY,
                    lineage_scope,
                    &source.partition_identity(),
                )
                .map_err(|stop| selected_basis::selection_lookup_denial(stop, Family::IDENTITY))?
        } else {
            Default::default()
        };
        let mut candidates = lineage
            .selected_retained_output_candidates(
                self.authority_identity().as_u64(),
                &self.installed_schema.binding_identity(),
                lineage_scope,
                lifecycle_observation.lifecycle_incarnation(),
                lifecycle_observation.reference_generation().get(),
                &output_bindings,
                source.partition_identity(),
                execution,
                &publication,
            )
            .map_err(|stop| selected_basis::selection_lookup_denial(stop, Family::IDENTITY))?;
        if let Some(product) = product
            && candidates.is_empty()
            && self
                .readmit_owned_output_candidate(
                    execution,
                    product,
                    lineage_scope,
                    source.partition_identity(),
                    &output_bindings,
                    &publication,
                    &mut lineage,
                )
                .map_err(|stop| selected_basis::selection_lookup_denial(stop, Family::IDENTITY))?
        {
            candidates = lineage
                .selected_retained_output_candidates(
                    self.authority_identity().as_u64(),
                    &self.installed_schema.binding_identity(),
                    lineage_scope,
                    lifecycle_observation.lifecycle_incarnation(),
                    lifecycle_observation.reference_generation().get(),
                    &output_bindings,
                    source.partition_identity(),
                    execution,
                    &publication,
                )
                .map_err(|stop| selected_basis::selection_lookup_denial(stop, Family::IDENTITY))?;
        }
        Ok((candidates, publication.owned_source_epoch().is_some()))
    }
}
