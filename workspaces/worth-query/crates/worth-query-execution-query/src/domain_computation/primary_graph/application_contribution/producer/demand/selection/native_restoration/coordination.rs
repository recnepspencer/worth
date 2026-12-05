use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn record_native_restored_output_prior<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &WorthQueryObservedSource<<<Family as WorthQueryProducerOutputFamily<Schema>>::Source as worth_query_declaration::facade::application_query::ApplicationQueryBinding<Schema>>::Query>,
        selected: &crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<
            '_,
            Schema,
        >,
        native: &mut crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess<'_>,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let foreign = || {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                Family::IDENTITY,
            )
        };
        let entry = self
            .installed_producers
            .entries
            .values()
            .find(|entry| {
                entry.declaration.output_family_type
                    == crate::equality_type_id::EqualityTypeId::of::<Family>()
                    && entry.declaration.owned_scope_entity.is_some()
            })
            .ok_or_else(foreign)?;
        let publisher = self
            .primary_provider
            .graph_ref()
            .application_publication_ref()
            .ok_or_else(foreign)?;
        let graph = self.primary_graph().ok_or_else(foreign)?;
        let meaning = worth_relational::facade::mvcc::RequiredOutputPublicationMeaning {
            implementation:
                worth_relational::facade::mvcc::RequiredOutputProducingImplementation::new(
                    entry.edition.build_identity(),
                    entry.edition.digest(),
                ),
            family: Family::IDENTITY.to_owned(),
            source_scope: source.source_root(),
            source_partition: worth_foundational::CanonicalDigestId::new(
                source.partition_identity(),
            ),
            source_epoch: worth_foundational::CanonicalDigestId::new(
                source.checkpoint_identity().bytes(),
            ),
        };
        let restored = native.with_runtime(graph, execution, foreign, |runtime| {
            runtime
                .readmit_restored_producer_prior(
                    execution,
                    &publisher.native,
                    selected.product().relational_basis(),
                    &meaning,
                )
                .map_err(native_denial)
        })?;
        if let Some(prior) = restored {
            self.primary_provider
                .graph_ref()
                .output_lineage_ref()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .record_native_restored_prior(
                    execution,
                    self.authority_identity().as_u64(),
                    &self.installed_schema.binding_identity(),
                    selected.product().observation(),
                    prior,
                )
                .map_err(|cause| transport_denial(cause, source.source_root()))?;
        }
        Ok(())
    }
}
