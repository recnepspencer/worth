use worth_foundational::facade::AspectValue;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;

use super::WorthQueryApplicationCommitReceipt;
use crate::domain_computation::authorization::{
    WorthQueryElevationApprovalBindingPermit, WorthQueryElevationRequestBinding,
};

/// Exact, move-only evidence that Query committed one requested elevation.
///
/// The receipt is descriptive until a later lifecycle transition consumes it;
/// it cannot itself authorize active elevated use.
#[derive(Debug)]
pub struct WorthQueryRequestedElevation {
    binding: WorthQueryElevationRequestBinding,
    commit: WorthQueryApplicationCommitReceipt,
}

impl WorthQueryRequestedElevation {
    pub const fn commit_receipt(&self) -> &WorthQueryApplicationCommitReceipt {
        &self.commit
    }

    pub fn publication_source(&self) -> super::WorthQueryApplicationCommitPublicationSource {
        self.commit.publication_source()
    }

    /// The canonical work of the request commit, by phase. A replay reports
    /// the admission work of its own request.
    pub const fn canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkPhases {
        self.commit.canonical_work()
    }

    pub const fn capability_identity(&self) -> [u8; 32] {
        self.binding.capability_identity()
    }

    pub fn capability_authority_identity(&self) -> &str {
        self.binding.capability_authority_identity()
    }

    super::elevation_receipt_subject::elevation_receipt_subject!(
        self,
        self.binding,
        self.binding.upper_bound()
    );

    pub fn elevation_key(&self) -> &str {
        self.binding.elevation_key()
    }

    pub const fn elevation_identity(&self) -> &AspectValue {
        self.binding.elevation_identity()
    }

    pub const fn requested_status(&self) -> &AspectValue {
        self.binding.requested_status()
    }

    pub fn review_key(&self) -> &str {
        self.binding.review_key()
    }

    pub const fn review_identity(&self) -> &AspectValue {
        self.binding.review_identity()
    }

    pub const fn review_status(&self) -> &AspectValue {
        self.binding.review_required_status()
    }

    const fn new(
        binding: WorthQueryElevationRequestBinding,
        commit: WorthQueryApplicationCommitReceipt,
    ) -> Self {
        Self { binding, commit }
    }

    pub const fn binding(&self) -> &WorthQueryElevationRequestBinding {
        &self.binding
    }

    pub fn apply_current_support(
        &mut self,
        current: crate::domain_computation::authorization::WorthQueryCurrentElevationSupport,
        access: &mut impl crate::ports::AdmittedCapabilityAccessElevationPort,
        subject: &str,
    ) -> Result<
        crate::domain_computation::authorization::WorthQueryRuntimeTimeSample,
        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
    > {
        self.binding.apply_current_support(current, access, subject)
    }

    pub(crate) fn into_approval_parts(
        self,
        _permit: WorthQueryElevationApprovalBindingPermit,
    ) -> (
        WorthQueryElevationRequestBinding,
        WorthQueryApplicationCommitReceipt,
    ) {
        (self.binding, self.commit)
    }

    pub(crate) const fn restore_after_approval(
        binding: WorthQueryElevationRequestBinding,
        commit: WorthQueryApplicationCommitReceipt,
        _permit: WorthQueryElevationApprovalBindingPermit,
    ) -> Self {
        Self { binding, commit }
    }
}

super::governance_transition_outcome::governance_transition_outcome! {
    /// Request commit takes the binding at materialization.
    /// Provider time must be inside the request window. Direct entry checks
    /// publication posture before advancement readmission. A denial carries
    /// no predecessor. Installed entry has no separate direct-denial input.
    WorthQueryElevationRequestOutcome,
    Requested(WorthQueryRequestedElevation) = WorthQueryRequestedElevation::new,
    requested_outcome(WorthQueryElevationRequestBinding),
    recovered (super::governance_transition_outcome::WorthQueryRecoveredApplicationCommitReceipt),
}
