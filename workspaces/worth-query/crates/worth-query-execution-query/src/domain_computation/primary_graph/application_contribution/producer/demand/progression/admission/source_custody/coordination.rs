use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::equality_type_id::EqualityTypeId as TypeId;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    pub fn recover_discovered_output_source<Discovery>(
        &self,
        receipt: &crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
        root_type: TypeId,
    ) -> Result<
        (
            crate::domain_computation::primary_graph::WorthQueryOutputDiscoveryRecipe<Discovery>,
            std::sync::Arc<
                crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
            >,
            crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
        ),
        WorthQueryOutputDemandDenial,
    >
    where
        Discovery: Clone + Send + Sync + 'static,
    {
        let (discovery, observation) = self
            .outputs
            .output_demands
            .recover_discovered_source::<Discovery>(receipt, root_type)?;
        let discovery = match discovery {
            Some(value) => value.into(),
            None => {
                let original = receipt.source_commit();
                let owner = original.owner_identity().durable().ok_or_else(|| {
                    denial(
                        WorthQueryOutputDemandDenialKind::ForeignSource,
                        "cold discovery requires a durable source",
                    )
                })?;
                let history = self
                    .installed_program_support()
                    .ok_or_else(|| {
                        denial(
                            WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                            "source support unavailable",
                        )
                    })?
                    .obligation_history();
                let row = history.output_sources().into_iter().find(|row| row.commit == worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(owner,original.ordinal())).ok_or_else(|| denial(WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,"source recipe unavailable"))?;
                crate::domain_computation::primary_graph::WorthQueryOutputDiscoveryRecipe::readmitted(row.discovery_recipe.as_deref().ok_or_else(|| denial(WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,"source recipe unavailable"))?)?
            }
        };
        let retained = crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation::from_product(
            self,
            crate::basis::WorthQueryProductObservationLease::from_observation(observation),
        );
        let prepared =
            crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource::from_parts(
                self.authority_identity().as_u64(),
                receipt.source_commit().clone(),
                receipt.product_branch().occurrence(),
                self.outputs.output_demands.clone(),
            );
        Ok((discovery, retained, prepared))
    }

    pub fn bind_prepared_output_source<Query, Value>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        prepared: &crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
        source: &crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
            Query,
            Value,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let observed = source
            .observed_sources()
            .first()
            .filter(|_| source.rows().len() == 1 && source.observed_sources().len() == 1);
        let Some(observed) = observed else {
            return Err(denial(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "prepared output source query did not return one owner-paired occurrence",
            ));
        };
        validate_prepared_source_carrier(self.authority_identity().as_u64(), prepared, observed)?;
        self.publish_output_source_bindings(phase, prepared, &[observed])?;
        self.outputs.output_demands.bind_prepared_output_source(
            &prepared.source_commit(),
            crate::domain_computation::primary_graph::application_output_demand::BoundOutputSource {
                scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(observed.source_root()),
                identity: observed.output_source_epoch().ok_or_else(|| {
                    denial(
                        WorthQueryOutputDemandDenialKind::ForeignSource,
                        "prepared output source has no product epoch",
                    )
                })?,
            },
        )
    }

    pub fn bind_prepared_output_sources<Query, Value>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        prepared: &crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
        sources: &[crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
            Query,
            Value,
        >],
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let identities = sources
            .iter()
            .map(|source| {
                let observed = source
                    .observed_sources()
                    .first()
                    .filter(|_| source.rows().len() == 1 && source.observed_sources().len() == 1)
                    .ok_or_else(|| {
                        denial(
                            WorthQueryOutputDemandDenialKind::ForeignSource,
                            "discovered root source did not return one owner-paired occurrence",
                        )
                    })?;
                validate_prepared_source_carrier(
                    self.authority_identity().as_u64(),
                    prepared,
                    observed,
                )?;
                Ok(crate::domain_computation::primary_graph::application_output_demand::BoundOutputSource {
                    scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(observed.source_root()),
                    identity: observed.output_source_epoch().ok_or_else(|| {
                        denial(
                            WorthQueryOutputDemandDenialKind::ForeignSource,
                            "discovered output source has no product epoch",
                        )
                    })?,
                })
            })
            .collect::<Result<Vec<_>, WorthQueryOutputDemandDenial>>()?;
        let observed = sources
            .iter()
            .filter_map(|source| source.observed_sources().first())
            .collect::<Vec<_>>();
        self.publish_output_source_bindings(phase, prepared, &observed)?;
        self.outputs
            .output_demands
            .ensure_discovered_sources_bound(&prepared.source_commit(), &identities)
    }

    pub fn discard_prepared_required_output_source(
        &self,
        prepared: crate::domain_computation::primary_graph::WorthQueryPreparedRequiredOutputSource,
    ) {
        if prepared.runtime_authority() == self.authority_identity().as_u64() {
            self.outputs
                .output_demands
                .discard_prepared_source(&prepared.source_commit());
        }
    }
}
