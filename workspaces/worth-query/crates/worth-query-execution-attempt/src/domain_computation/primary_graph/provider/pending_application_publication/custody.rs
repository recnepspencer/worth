//! Exact pending publication custody survives every retry and terminal cutover.
use super::{WorthQueryPrimaryGraphApplicationAttempt, WorthQueryPrimaryGraphCommittedApplication};
use crate::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationOwner;
use std::sync::Arc;
use worth_query_execution_runtime::facade::ports::ProductPublicationReceiptInternalPort as _;

/// What roots a pending publication: an authored application attempt, a
/// settlement commit (no root attempt, idempotency, or application receipt),
/// or already settled.
pub(super) enum PendingPublicationRoot {
    Application(Box<PendingApplicationRoot>),
    Settlement(Box<PendingSettlementRoot>),
    Settled,
}

pub(super) struct PendingApplicationRoot {
    pub(super) idempotency: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding,
    pub(super) attempt: WorthQueryPrimaryGraphApplicationAttempt,
    pub(super) application: WorthQueryPrimaryGraphCommittedApplication,
    pub(super) emitted_effect_count: usize,
    pub(super) outcome_identity: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity,
    pub(super) source_read_stop: Option<worth_relational::facade::transactions::RelationalExecutionDenialCause>,
    pub(super) required_prerequisites:
        Option<crate::domain_computation::primary_graph::PreparedPrerequisiteClaims>,
    pub(super) prepared_lineage_slot:
        Option<crate::domain_computation::primary_graph::output_lineage::PreparedOutputLineageSlot>,
}

pub(super) struct PendingSettlementRoot {
    pub(super) completion: crate::domain_computation::primary_graph::provider::WorthQuerySettlementCompletion,
    pub(super) product_publication:
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationReceipt,
    pub(super) before_observation: worth_runtime_world::facade::ProductBranchObservation,
    pub(super) causality_delivery:
        crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation,
}

pub struct WorthQueryPendingApplicationPublication {
    pub(super) members: Vec<crate::domain_computation::primary_graph::provider::CoupledApplicationMember>,
    pub(super) group_emissions: Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch>,
    pub(super) predicate: Option<PredicatePreparationOwner>,
    pub(super) product_incarnation: worth_runtime_world::facade::ProductBranchIncarnation,
    pub(super) before: Option<worth_relational::facade::snapshots::SnapshotHandle>,
    pub(super) next_basis: worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    pub(super) committed: Arc<worth_relational::facade::transactions::CommitResult>,
    pub(super) receipt_basis_lease:
        Option<worth_relational::facade::branch::RelationalBranchRetentionLease>,
    pub(super) root: PendingPublicationRoot,
}

impl WorthQueryPendingApplicationPublication {
    pub fn new(
        attempt: WorthQueryPrimaryGraphApplicationAttempt,
        before: worth_relational::facade::snapshots::SnapshotHandle,
        next_basis: worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        committed: Arc<worth_relational::facade::transactions::CommitResult>,
        application: WorthQueryPrimaryGraphCommittedApplication,
        required_prerequisites: Option<
            crate::domain_computation::primary_graph::PreparedPrerequisiteClaims,
        >,
        prepared_lineage_slot: Option<
            crate::domain_computation::primary_graph::output_lineage::PreparedOutputLineageSlot,
        >,
    ) -> Self {
        let product_incarnation = application
            .committed_product_publication()
            .product_incarnation();
        let idempotency = application.commit_evidence().idempotency();
        let source_read_stop = application.commit_evidence().source_request_stop();
        let emitted_effect_count = attempt.emitted_effect_count();
        let outcome_identity = attempt.outcome_identity();
        Self {
            members: Vec::new(),
            group_emissions: None,
            predicate: None,
            product_incarnation,
            before: Some(before),
            next_basis,
            committed,
            receipt_basis_lease: None,
            root: PendingPublicationRoot::Application(Box::new(PendingApplicationRoot {
                idempotency,
                attempt,
                application,
                emitted_effect_count,
                outcome_identity,
                source_read_stop,
                required_prerequisites,
                prepared_lineage_slot,
            })),
        }
    }

    /// Pending publication rooted in a merge settlement commit rather than an
    /// authored application attempt.
    pub fn new_settlement(
        before: worth_relational::facade::snapshots::SnapshotHandle,
        next_basis: worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        committed: Arc<worth_relational::facade::transactions::CommitResult>,
        product_publication: crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationReceipt,
        before_observation: worth_runtime_world::facade::ProductBranchObservation,
        causality_delivery: crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation,
        completion: crate::domain_computation::primary_graph::provider::WorthQuerySettlementCompletion,
    ) -> Self {
        let product_incarnation = product_publication
            .publication()
            .new_product_head()
            .lifecycle_incarnation();
        Self {
            members: Vec::new(),
            group_emissions: None,
            predicate: None,
            product_incarnation,
            before: Some(before),
            next_basis,
            committed,
            receipt_basis_lease: None,
            root: PendingPublicationRoot::Settlement(Box::new(PendingSettlementRoot {
                product_publication,
                before_observation,
                causality_delivery,
                completion,
            })),
        }
    }

    pub fn retain_members(
        &mut self,
        members: Vec<crate::domain_computation::primary_graph::provider::CoupledApplicationMember>,
        emissions: Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch>,
    ) {
        self.members = members;
        self.group_emissions = emissions;
    }

    pub fn omit_shared_before_lease(&mut self) {
        self.before = None;
    }

    pub(super) fn release_before(
        &mut self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
    ) {
        if let Some(before) = self.before.take() {
            crate::relational_snapshot_release::release_query_snapshot(runtime, &before);
        }
    }

    pub(super) const fn product_incarnation(
        &self,
    ) -> worth_runtime_world::facade::ProductBranchIncarnation {
        self.product_incarnation
    }

    pub(super) fn is_settled(&self) -> bool {
        matches!(self.root, PendingPublicationRoot::Settled)
    }

    pub(super) fn has_dispatch_outbox(&self) -> bool {
        match &self.root {
            PendingPublicationRoot::Application(root) => root.attempt.dispatch_outbox().is_some(),
            PendingPublicationRoot::Settlement(_) | PendingPublicationRoot::Settled => false,
        }
    }

    pub(super) fn application_root(&self) -> Option<&PendingApplicationRoot> {
        match &self.root {
            PendingPublicationRoot::Application(root) => Some(root),
            PendingPublicationRoot::Settlement(_) | PendingPublicationRoot::Settled => None,
        }
    }

    pub(super) fn application_root_mut(&mut self) -> Option<&mut PendingApplicationRoot> {
        match &mut self.root {
            PendingPublicationRoot::Application(root) => Some(root),
            PendingPublicationRoot::Settlement(_) | PendingPublicationRoot::Settled => None,
        }
    }

    pub(super) fn idempotency(
        &self,
    ) -> Option<
        crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding,
    >{
        self.application_root().map(|root| root.idempotency)
    }
}
