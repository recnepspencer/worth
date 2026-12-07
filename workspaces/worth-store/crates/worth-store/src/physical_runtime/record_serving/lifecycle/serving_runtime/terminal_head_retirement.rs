//! Serving's reach to the owners of one terminal head retired.

use worth_store_physical_format::ReleaseCustodyHeadKeyV1;

use super::ServingPhysicalRuntime;
use crate::physical_runtime::{
    durability::{
        AdmittedTerminalHeadRetirement, PhysicalBlobSessionClaim, PhysicalReclaimAttempt,
        ReleaseCertificateCapacityDenial, ReleaseHeadCapacityCharge, TerminalHeadNoRetryClaim,
        TerminalHeadPublicationExcluded, TerminalHeadRetirementAdmissionDenial,
        TerminalHeadRetryClaimDenial,
    },
    CompletedPhysicalMutation, PhysicalProtectedRootObservation,
};

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn admit_terminal_head_retirement(
        &self,
        claim: &mut PhysicalBlobSessionClaim,
        inspector: PhysicalProtectedRootObservation,
        key: ReleaseCustodyHeadKeyV1,
        charge: ReleaseHeadCapacityCharge,
    ) -> Result<AdmittedTerminalHeadRetirement, TerminalHeadRetirementAdmissionDenial> {
        let parts = self.read_parts().map_err(|denial| {
            TerminalHeadRetirementAdmissionDenial::Claim(
                crate::physical_runtime::durability::PhysicalBlobSessionClaimDenial::Protection(
                    denial,
                ),
            )
        })?;
        parts
            .publication
            .admit_terminal_head_retirement(claim, inspector, key, charge)
    }

    pub(in crate::physical_runtime) fn attest_no_terminal_head_retry_claim(
        &self,
        publication: &TerminalHeadPublicationExcluded,
    ) -> Result<TerminalHeadNoRetryClaim, TerminalHeadRetryClaimDenial> {
        let parts = self
            .admit_parts()
            .map_err(|_| TerminalHeadRetryClaimDenial::OwnerReleased)?;
        parts
            .publication
            .attest_no_terminal_head_retry_claim(publication)
    }

    pub(in crate::physical_runtime) fn commit_terminal_head_retirement(
        &self,
        attempt: &PhysicalReclaimAttempt,
        completed: &CompletedPhysicalMutation,
    ) -> Result<(), ReleaseCertificateCapacityDenial> {
        let parts = self
            .admit_parts()
            .map_err(|_| ReleaseCertificateCapacityDenial::SelectedLedgerUnavailable)?;
        parts
            .publication
            .commit_terminal_head_retirement(attempt, completed)
    }
}
