use std::sync::Arc;

use super::{WorthQueryPrimaryGraphProvider, WorthQueryPrimaryLogicalGraph};

impl WorthQueryPrimaryGraphProvider {
    pub fn install(graph: super::WorthQueryPrimaryGraphIntegrationHandle, fault_port: Arc<dyn super::fault_port::WorthQueryPrimaryGraphFaultPort>, maximum_concurrent_graph_work: std::num::NonZeroUsize, resource_support: super::WorthQueryPrimaryGraphResourceSupport, installed_operations: Arc<worth_query_installation::facade::InstalledOperationCatalog>, candidate_executor: &'static dyn worth_query_execution_kernel::facade::CandidateExecutor) -> (
        Arc<crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor>,
        Arc<Self>,
    ){
        let provider = Arc::new(Self {
            publication_fault_control: Default::default(),
            managed_cleanup_control: Default::default(),
            graph,
            installed_operations,
            candidate_executor,
            resource_support,
            branch_commit_coordination:
                super::branch_commit_coordination::WorthQueryApplicationBranchCommitCoordinator::new(),
            live_delivery: crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveDeliverySource::default(),
            attempts: super::application_attempt_state::SharedApplicationAttemptStore::default(),
            application_attempt_operation_control: Default::default(),
            application_attempt_work: Default::default(),
            completed_commit_evidence: std::sync::Mutex::new(
                super::session_commit::WorthQueryCompletedCommitEvidenceStore::default(),
            ),
            unpublished_idempotency:
                super::unpublished_idempotency::SharedUnpublishedIdempotencyStore::new(
                    super::unpublished_idempotency::WorthQueryUnpublishedIdempotencyStore::new(
                        None,
                    ),
                ),
            receipt_basis_retention: std::sync::Arc::new(std::sync::Mutex::new(Default::default())),
            outstanding_dispatch: Default::default(),
            attempt_scratch: Default::default(),
            inbound_terminal_index: Default::default(),
            pending_application_publications:
                super::pending_application_publication::registry::WorthQueryPendingApplicationPublicationRegistryOwner::new(
                    super::pending_application_publication::registry::WorthQueryPendingApplicationPublicationRegistry::new(
                        maximum_concurrent_graph_work.get(),
                    ),
                ),
            fault_port,
            original_meaning_support: Default::default(),
            correction_material: Default::default(),
            world_history: std::sync::OnceLock::new(),
            managed_views_execution: std::sync::OnceLock::new(),
            blob_custody: std::sync::OnceLock::new(),
            teardown_sentinel: Default::default(),
        });
        let anchor = Arc::new(
            crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor::install_decision_capable::<
                WorthQueryPrimaryLogicalGraph,
                crate::domain_computation::runtime_ports::PrimaryGraphProviderArc,
            >(crate::domain_computation::runtime_ports::PrimaryGraphProviderArc(Arc::clone(&provider))),
        );
        (anchor, provider)
    }
}
