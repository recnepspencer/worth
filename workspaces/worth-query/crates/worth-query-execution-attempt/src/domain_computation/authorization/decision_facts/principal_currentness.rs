use std::sync::Arc;

use crate::domain_computation::primary_graph::authenticated_principal::GlobalPrincipalCurrentness;
use crate::domain_computation::primary_graph::{
    WorthQueryAuthenticatedPrincipal, WorthQueryPrimaryPrincipalBindingLayout,
};
use crate::domain_computation::primary_graph::WorthQueryPrincipalFreshnessEvidence;

#[derive(Clone)]
pub struct WorthQueryPrincipalCurrentnessDependency {
    session_identity:
        crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    binding: Arc<str>,
    entity: worth_relational::facade::identity::EntityId,
    runtime: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
    source: CurrentnessSource,
    freshness: WorthQueryPrincipalFreshnessEvidence,
    external_identity:
        Arc<worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity>,
}

#[derive(Clone)]
enum CurrentnessSource {
    Branched(WorthQueryPrimaryPrincipalBindingLayout),
    Global(GlobalPrincipalCurrentness),
}

impl WorthQueryPrincipalCurrentnessDependency {
    pub fn principal_sequence(&self) -> Option<worth_runtime_world::facade::SubstrateSeq> {
        self.global_currentness()
            .map(GlobalPrincipalCurrentness::sequence)
    }

    /// Live global identity evidence, when the principal came from the
    /// Home-wide registry rather than a branch principal binding.
    pub const fn global_currentness(&self) -> Option<&GlobalPrincipalCurrentness> {
        match &self.source {
            CurrentnessSource::Branched(_) => None,
            CurrentnessSource::Global(evidence) => Some(evidence),
        }
    }

    pub fn principal_kind(&self) -> worth_relational::facade::identity::KindId {
        match &self.source {
            CurrentnessSource::Branched(layout) => layout.principal_kind,
            CurrentnessSource::Global(evidence) => evidence.subject_kind(),
        }
    }

    pub fn durable_is_portable(&self) -> bool {
        matches!(self.source, CurrentnessSource::Branched(_))
            && self.freshness.durable_view(&self.binding).is_portable()
    }
    pub fn durable_view(&self) -> impl serde::Serialize + '_ {
        self.freshness.durable_view(&self.binding)
    }
    pub fn capture<Schema, Principal, PrincipalIdentity>(
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        layout: &WorthQueryPrimaryPrincipalBindingLayout,
    ) -> Self {
        Self::capture_source(
            session_identity,
            principal,
            CurrentnessSource::Branched(layout.clone()),
        )
    }

    pub fn capture_global<Schema, Principal, PrincipalIdentity>(
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    ) -> Option<Self> {
        let source = CurrentnessSource::Global(principal.global_currentness()?.clone());
        Some(Self::capture_source(session_identity, principal, source))
    }

    fn capture_source<Schema, Principal, PrincipalIdentity>(
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        source: CurrentnessSource,
    ) -> Self {
        Self {
            session_identity,
            binding: Arc::from(principal.binding()),
            entity: principal.principal_entity_id(),
            runtime: principal.runtime_authority(),
            source,
            freshness: principal.freshness().clone(),
            external_identity: Arc::new(principal.external_identity().clone()),
        }
    }

    pub const fn session_identity(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity {
        self.session_identity
    }

    /// Typed identity resolved by native admission, not a decoded durable snapshot.
    pub fn external_identity(
        &self,
    ) -> &Arc<worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity>
    {
        &self.external_identity
    }

    pub(in crate::domain_computation::authorization) fn admits_graph_principal(
        &self,
        graph_work: &crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession,
    ) -> bool {
        self.entity == graph_work.principal() && self.runtime == graph_work.runtime_authority()
    }

    pub fn retained_for_session(
        &self,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    ) -> Self {
        Self {
            session_identity,
            binding: Arc::clone(&self.binding),
            entity: self.entity,
            runtime: self.runtime,
            source: self.source.clone(),
            freshness: self.freshness.clone(),
            external_identity: Arc::clone(&self.external_identity),
        }
    }

    pub(super) fn source_query_facts(
        &self,
        admit: impl FnOnce(usize) -> Result<(), worth_relational::facade::mvcc::CompanionPreflightStop>,
    ) -> Result<
        Vec<crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact>,
        worth_relational::facade::mvcc::CompanionPreflightStop,
    > {
        match &self.source {
            CurrentnessSource::Branched(layout) => self.freshness.source_query_facts(layout, admit),
            CurrentnessSource::Global(_) => Ok(Vec::new()),
        }
    }

    pub fn remains_current_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<
        bool,
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind,
    > {
        match &self.source {
            CurrentnessSource::Branched(layout) => self
                .freshness
                .remains_current_in(execution, runtime, snapshot, layout, &self.binding)
                .map_err(worth_query_execution_runtime::facade::principal_currentness),
            CurrentnessSource::Global(evidence) => Ok(evidence
                .validate(execution, runtime, snapshot, &self.binding)
                .is_ok()),
        }
    }
}

pub mod court_doors_for_test;
