//! A declared source uses its installed family Query and applicable Preserve.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::coupled_outputs::DeclaredCoupledOutputDemand;
impl<Schema: ApplicationSchema> WorthQueryInstalledApplicationProducerRegistry<Schema> {
    pub(crate) fn declared_coupled_source(
        &self,
        demand: &DeclaredCoupledOutputDemand,
    ) -> Result<&Arc<InstalledProducerProvider<Schema>>, WorthQueryOutputDemandDenial> {
        self.entries
            .values()
            .find(|entry| {
                entry.declaration.output_family_type == demand.family_type
                    && entry.declaration.source_type == demand.source_binding_type
            })
            .ok_or_else(|| {
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::ProducerUnavailable,
                    demand.family,
                )
            })
    }
    pub(crate) fn declared_coupled_producer(
        &self,
        demand: &DeclaredCoupledOutputDemand,
        profile: &str,
        lifecycle: super::super::WorthQueryProducerLifecyclePosture,
        settlement: bool,
    ) -> Result<&Arc<InstalledProducerProvider<Schema>>, WorthQueryOutputDemandDenial> {
        self.select_matching_entry(
            |entry| {
                entry.declaration.output_family_type == demand.family_type
                    && entry.declaration.source_type == demand.source_binding_type
                    && if settlement {
                        entry.declaration.fresh_evaluation
                    } else {
                        !entry.declaration.merge_only
                    }
                    && entry.declaration.applicability.iter().any(|applies| {
                        applies.lifecycle() == lifecycle && applies.profile_kind() == profile
                    })
            },
            WorthQueryOutputDemandDenialKind::MissingApplicableProducer,
            demand.family,
        )
    }
}

impl<S: ApplicationSchema> WorthQueryInstalledApplicationProducerRegistry<S> {
    pub(crate) fn declared_dependency_scopes(
        &self,
        application: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<S>,
        families: &[std::any::TypeId],
    ) -> Result<
        Vec<super::super::super::authored_edit::ProducerDependencyScopes>,
        WorthQueryOutputDemandDenial,
    > {
        self.entries
            .values()
            .filter(|entry| {
                families
                    .iter()
                    .any(|family| entry.declaration.output_family_type == TypeId::from(*family))
            })
            .map(|entry| entry.executor.dependency_scopes(application))
            .collect()
    }
}
