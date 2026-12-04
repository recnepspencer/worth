use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;
use worth_relational::facade::identity::EntityId;

use worth_query_execution_lineage::facade::ports::CommitReceiptPreimagePort as _;

use super::{WorthQueryApplicationCommitReceipt, WorthQueryRequestedElevation};
use crate::domain_computation::authorization::{
    WorthQueryAuthorizationDecisionFact, WorthQueryElevationApprovalBinding,
    WorthQueryElevationRequestBinding, WorthQueryRetainedCapabilityRequest,
};

/// Move-only authority proving that Query committed the exact approval.
#[derive(Debug)]
pub struct WorthQueryApprovedElevation {
    binding: WorthQueryElevationApprovalBinding,
    approval_commit: WorthQueryApplicationCommitReceipt,
}

impl WorthQueryApprovedElevation {
    pub(crate) const fn approval_commit_receipt(&self) -> &WorthQueryApplicationCommitReceipt {
        &self.approval_commit
    }

    pub fn publication_source(&self) -> super::WorthQueryApplicationCommitPublicationSource {
        self.approval_commit.publication_source()
    }

    /// The canonical work of the approval commit, by phase. A replay reports
    /// the admission work of its own request.
    pub const fn approval_canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkPhases {
        self.approval_commit.canonical_work()
    }

    pub const fn approval_changed_record_count(&self) -> usize {
        self.approval_commit.changed_record_count()
    }

    pub const fn approval_emitted_effect_count(&self) -> usize {
        self.approval_commit.emitted_effect_count()
    }

    pub const fn approval_product_publication(
        &self,
    ) -> &super::WorthQueryCommittedProductPublication {
        self.approval_commit.committed_product_publication()
    }

    pub fn approval_retained_preimage(
        &self,
    ) -> Option<&crate::domain_computation::application_aftermath::WorthQueryRetainedPreImage> {
        self.approval_commit.retained_preimage()
    }

    pub fn request_retained_preimage(
        &self,
    ) -> Option<&crate::domain_computation::application_aftermath::WorthQueryRetainedPreImage> {
        self.binding.request_commit().retained_preimage()
    }

    pub fn approval_mutation_work(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryPrimaryMutationWorkEvidence>
    {
        self.approval_commit.mutation_work()
    }

    pub fn request_mutation_work(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryPrimaryMutationWorkEvidence>
    {
        self.binding.request_commit().mutation_work()
    }

    pub fn commits_share_branch(&self) -> bool {
        self.binding.request_commit().terminal().branch()
            == self.approval_commit.terminal().branch()
    }

    super::elevation_receipt_subject::elevation_receipt_subject!(
        self,
        self.binding.requested(),
        self.binding.requested().upper_bound()
    );
    super::elevation_receipt_subject::elevation_receipt_entities!(self, self.binding);

    pub fn belongs_to_lifecycle(
        &self,
        runtime_authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
        branch: &worth_relational::facade::history::BranchId,
        capability_identity: [u8; 32],
        capability_authority_identity: &str,
    ) -> bool {
        *self.binding.requested().runtime_authority() == runtime_authority
            && self.binding.requested().branch() == branch
            && self.binding.requested().capability_identity() == capability_identity
            && self.binding.requested().capability_authority_identity()
                == capability_authority_identity
            && self.binding.request_commit().terminal().branch() == branch
            && self.approval_commit.terminal().branch() == branch
            && self.binding.request_commit().provider_runtime_instance_id()
                == self.approval_commit.provider_runtime_instance_id()
    }

    pub const fn request_binding(&self) -> &WorthQueryElevationRequestBinding {
        self.binding.requested()
    }

    pub fn support_remains_current_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        bridge: &worth_runtime_bridge::facade::BridgeAuthorizationRuntime,
    ) -> Result<bool, worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        self.binding
            .requested()
            .supporting()
            .decision()
            .remains_current_in(execution, runtime, snapshot, bridge)
    }

    pub fn support_decision(&self) -> &WorthQueryAuthorizationDecisionFact {
        self.binding.requested().supporting().decision()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn admits_active_use(
        &self,
        runtime_authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
        branch: &worth_relational::facade::history::BranchId,
        capability_identity: [u8; 32],
        capability_authority_identity: &str,
        request: &WorthQueryRetainedCapabilityRequest,
        elevation: EntityId,
        grant: EntityId,
    ) -> bool {
        self.belongs_to_lifecycle(
            runtime_authority,
            branch,
            capability_identity,
            capability_authority_identity,
        ) && self.binding.requested().upper_bound().capability_identity() == capability_identity
            && self.binding.elevation() == elevation
            && self
                .binding
                .requested()
                .upper_bound()
                .matches_active_request(request, elevation, grant)
    }
}

super::governance_transition_outcome::governance_transition_outcome! {
    /// Approving a requested elevation.
    ///
    /// The sealed program takes the binding at materialization.
    /// Provider time must be inside the request window. A direct denial is mapped
    /// after advancement readmission and returns the requested elevation.
    WorthQueryElevationApprovalOutcome,
    Approved(WorthQueryApprovedElevation) = approved,
    approved_outcome(WorthQueryElevationApprovalBinding) => into_requested: WorthQueryRequestedElevation,
    recovered {
        receipt: super::governance_transition_outcome::WorthQueryRecoveredApplicationCommitReceipt,
        requested: WorthQueryRequestedElevation,
    } using requested,
}

fn approved(
    binding: WorthQueryElevationApprovalBinding,
    approval_commit: WorthQueryApplicationCommitReceipt,
) -> WorthQueryApprovedElevation {
    WorthQueryApprovedElevation {
        binding,
        approval_commit,
    }
}
