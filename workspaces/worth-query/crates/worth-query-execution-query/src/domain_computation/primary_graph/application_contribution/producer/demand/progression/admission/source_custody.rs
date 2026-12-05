use super::*;
use crate::domain_computation::primary_graph::ReadObservationRuntimeExt;
use worth_query_execution_runtime::facade::ports::PerformedRelationalProductChangeInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

pub fn validate_prepared_source_carrier<Query>(
    runtime_authority: u64,
    prepared: &crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
    observed: &crate::domain_computation::primary_graph::WorthQueryObservedSource<Query>,
) -> Result<(), WorthQueryOutputDemandDenial> {
    if prepared.runtime_authority() != runtime_authority {
        return Err(denial(
            WorthQueryOutputDemandDenialKind::ForeignSource,
            "prepared output source belongs to another Query runtime",
        ));
    }
    if observed.selected_product_commit() != Some(&prepared.source_commit()) {
        return Err(denial(
            WorthQueryOutputDemandDenialKind::ForeignSource,
            "prepared output source belongs to another product commit",
        ));
    }
    if observed.selected_product_occurrence() != Some(prepared.product_occurrence()) {
        return Err(denial(
            WorthQueryOutputDemandDenialKind::ForeignSource,
            "prepared output source belongs to another product occurrence",
        ));
    }
    Ok(())
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    pub fn retain_required_output_source_carrier(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        receipt: crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
        change: std::sync::Arc<crate::domain_computation::execution_runtime::product_world::WorthQueryPerformedRelationalProductChange>,
        observation: worth_runtime_world::facade::ProductBranchObservation,
        preparation: &crate::domain_computation::primary_graph::application_output_demand::WorthQueryRequiredOutputSourcePreparation,
        root_kind: crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind,
        discovery: Option<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
    ) -> Result<
        (
            crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
            std::sync::Arc<
                crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
            >,
        ),
        WorthQueryOutputDemandDenial,
    > {
        if !std::sync::Arc::ptr_eq(
            change.root_identity(),
            &self.product_runtime.root_identity(),
        ) || change.product_branch_identity() != observation.branch_identity()
            || change.product_commit() != receipt.source_commit()
            || !receipt.is_selected_at(&observation)
            || observation.selected_commit() != change.product_commit()
        {
            return Err(denial(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "original performed carrier differs from its published receipt",
            ));
        }
        let retained = crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation::from_product(
            self,
            crate::basis::WorthQueryProductObservationLease::from_observation(observation.clone()),
        );
        let product_occurrence = observation.lifecycle_incarnation();
        let source_commit = self.outputs.output_demands.retain_performed_source(
            crate::domain_computation::primary_graph::application_output_demand::WorthQueryRetainedOutputDemandSource {
                receipt,
                change: Some(change),
                observation,
                output_source_identity: None,
            },
            preparation,
            root_kind,
            discovery,
            self.installed_program_support().map(|support| (support.lifecycle(), execution)),
        )?;
        Ok((
            crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource::from_parts(
                self.authority_identity().as_u64(),
                source_commit,
                product_occurrence,
                self.outputs.output_demands.clone(),
            ),
            retained,
        ))
    }
}

mod coordination;
