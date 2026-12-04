use worth_foundational::facade::AspectValue;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;
use worth_relational::facade::identity::EntityId;

use super::{WorthQueryApplicationCommitReceipt, WorthQueryApprovedElevation};
use crate::domain_computation::authorization::WorthQueryElevationCloseBinding;

/// Move-only obligation produced only after the approved elevation is closed.
#[derive(Debug)]
pub struct WorthQueryMandatoryReview {
    binding: WorthQueryElevationCloseBinding,
    close_commit: WorthQueryApplicationCommitReceipt,
}

impl WorthQueryMandatoryReview {
    pub const fn closure_kind(&self) -> WorthQueryElevationClosureKind {
        self.binding.closure_kind()
    }

    pub const fn closed_at(&self) -> &AspectValue {
        self.binding.closed_at()
    }

    pub const fn closer(&self) -> EntityId {
        self.binding.closer()
    }

    pub fn publication_source(&self) -> super::WorthQueryApplicationCommitPublicationSource {
        self.close_commit.publication_source()
    }

    /// The canonical work of the close commit, by phase. A replay reports the
    /// admission work of its own request.
    pub const fn canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkPhases {
        self.close_commit.canonical_work()
    }

    super::elevation_receipt_subject::elevation_receipt_subject!(
        self,
        self.binding.approved(),
        self.binding.approved()
    );
    super::elevation_receipt_subject::elevation_receipt_entities!(self, self.binding.approved());

    pub const fn approved(&self) -> &WorthQueryApprovedElevation {
        self.binding.approved()
    }

    pub fn belongs_to_lifecycle(
        &self,
        runtime_authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
        branch: &worth_relational::facade::history::BranchId,
        capability_identity: [u8; 32],
        capability_authority_identity: &str,
    ) -> bool {
        self.binding.approved().belongs_to_lifecycle(
            runtime_authority,
            branch,
            capability_identity,
            capability_authority_identity,
        ) && self.close_commit.terminal().branch() == branch
            && self.close_commit.provider_runtime_instance_id()
                == self
                    .binding
                    .approved()
                    .approval_commit_receipt()
                    .provider_runtime_instance_id()
    }
}

super::governance_transition_outcome::governance_transition_outcome! {
    /// Closing an approved elevation.
    ///
    /// The sealed program takes the binding at materialization.
    /// Provider time must agree with the closure classification. Revocation is
    /// before expiry and expiry closure is at or after expiry. A direct denial
    /// returns the approved elevation after advancement readmission.
    WorthQueryElevationCloseOutcome,
    Closed(WorthQueryMandatoryReview) = closed,
    closed_outcome(WorthQueryElevationCloseBinding) => into_approved: WorthQueryApprovedElevation,
    recovered {
        receipt: super::governance_transition_outcome::WorthQueryRecoveredApplicationCommitReceipt,
        approved: WorthQueryApprovedElevation,
    } using approved,
}

fn closed(
    binding: WorthQueryElevationCloseBinding,
    close_commit: WorthQueryApplicationCommitReceipt,
) -> WorthQueryMandatoryReview {
    WorthQueryMandatoryReview {
        binding,
        close_commit,
    }
}

use worth_query_execution_contracts::facade::WorthQueryElevationClosureKind;
