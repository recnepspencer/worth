//! Access to live execution and graph participation custody.
use super::*;
use crate::domain_computation::execution_runtime::QueryExecutionRuntimeInternalPort as _;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    pub fn primary_graph_authority(
        &self,
    ) -> &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority {
        self.graph_participation()
    }
    /// The installed graph authority identity every read shares.
    pub fn graph_authority_identity(&self) -> &std::sync::Arc<str> {
        self.graph_participation().authority_identity()
    }
    pub(super) fn graph_participation(
        &self,
    ) -> &super::home_retirement::PrimaryGraphParticipationCustody {
        self.graph_participation
            .as_ref()
            .expect("a live application owns its graph authority")
    }
    pub(crate) fn source_meanings(
        &self,
    ) -> &super::super::application_query::observed_source::source_identity::WorthQueryObservedSourceMeaningRegistry{
        self.observed_source_meanings
            .as_ref()
            .expect("a live application owns its source meanings")
    }

    pub fn execution_mut(&mut self) -> &mut WorthQueryExecutionRuntime {
        self.execution_owner
            .as_mut()
            .expect("a live application owns its execution runtime")
    }
    pub fn execution(&self) -> &WorthQueryExecutionRuntime {
        self.execution_owner
            .as_ref()
            .expect("a live application owns its execution runtime")
    }
    pub(crate) fn authority_identity(
        &self,
    ) -> crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity {
        self.execution().authority_identity()
    }
    pub fn primary_graph(&self) -> Option<&super::super::WorthQueryPrimaryGraph> {
        self.execution().primary_graph()
    }
    pub fn installed_packages(
        &self,
    ) -> &worth_query_installation::facade::WorthQueryInstalledPackageIndex {
        self.execution().installed_packages()
    }
    pub fn retain_installed_packages(
        &self,
    ) -> Arc<worth_query_installation::facade::WorthQueryInstalledPackageIndex> {
        self.execution().retain_installed_packages()
    }
    pub fn retain_primary_graph_integration_handle(
        &self,
    ) -> Option<super::super::WorthQueryPrimaryGraphIntegrationHandle> {
        self.execution().retain_primary_graph_integration_handle()
    }
}
