//! Candidate source meaning is retained without issuing a Current observation.

use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryRuntimeSourceIdentity;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

use crate::domain_computation::primary_graph::application_attempt::fact::source_read_authorization::applied_query::SourceReadAuthorizationAppliedQueryExt;
use std::marker::PhantomData;
use super::*;
use worth_relational::facade::identity::EntityId;

use worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity;

pub struct AppliedQuerySource<Query, Value> {
    pub value: Value,
    pub candidate:
        RelationalAppliedCandidateReadIdentity,
    // The admitted query scope is distinct from its selected projection row.
    pub model_root: EntityId,
    pub query: [u8; 32],
    pub runtime_authority: u64,
    pub schema_binding: worth_query_installation::facade::ApplicationSchemaBindingIdentity,
    pub admitted_parameters: worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters,
    parameters: [u8; 32],
    pub meaning: std::sync::Arc<source_identity::WorthQueryObservedSourceMeaning>,
    pub managed: Option<std::sync::Arc<
        super::super::managed_index::applied_read::AppliedManagedSourceSupport,
    >>,
    pub closure: std::sync::Arc<super::super::SourceQueryReadClosure>,
    marker: PhantomData<fn() -> Query>,
}
impl<Query, Value> AppliedQuerySource<Query, Value> {
    pub fn retain_selected_membership(&self) -> Option<super::WorthQueryObservedSourceSelection> {
        if self.managed.is_some() {
            return None;
        }
        super::WorthQueryObservedSourceSelection::complete(
            self.runtime_authority,
            self.schema_binding.clone(),
            std::sync::Arc::clone(&self.meaning),
            None,
        )
    }

    pub fn has_complete_output_dependencies(&self) -> bool {
        let footprint = self.meaning.footprint();
        footprint.complete && footprint.root_selection.is_some()
    }
    pub fn into_publication_source(
        self,
        lifecycle: crate::domain_computation::primary_graph::application_contribution::WorthQueryProducerLifecyclePosture,
    ) -> AppliedSourcePublication {
        AppliedSourcePublication {
            managed: self.managed.map(|m| {
                m as std::sync::Arc<
                    dyn worth_query_execution_lineage::facade::ports::AppliedManagedSourcePort,
                >
            }),
            meaning: self.meaning,
            closure: self.closure
                as std::sync::Arc<
                    dyn worth_query_execution_lineage::facade::ports::SourceReadClosurePort,
                >,
            lifecycle,
        }
    }

    pub fn runtime_source_identity(&self) -> WorthQueryRuntimeSourceIdentity {
        self.meaning.runtime_idempotency_identity()
    }
    pub fn root(&self) -> EntityId {
        self.meaning.footprint().root
    }
    pub fn binding_order(&self) -> ([u8; 32], [u8; 32], EntityId) {
        (self.query, self.parameters, self.root())
    }
    pub fn partition(&self) -> [u8; 32] {
        self.parameters
    }
    pub fn idempotency_identity(&self) -> [u8; 32] {
        self.meaning.runtime_idempotency_identity().bytes()
    }
    pub fn checkpoint_identity(&self) -> [u8; 32] {
        self.meaning.checkpoint_identity().bytes()
    }
}

mod coordination;
