//! Commit-snapshot readmission of an approval from its durable, descriptive basis.

use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;

use crate::domain_computation::authorization::WorthQueryWorkflowApprovalAuthorityBasis;

fn support_matches_primary(
    authority: &WorthQueryWorkflowApprovalAuthorityBasis,
    support: &crate::domain_computation::authorization::workflow_approval_authority::WorthQueryWorkflowApprovalSupportBasis,
) -> bool {
    use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
    use crate::domain_computation::authorization::WorthQueryCapabilitySupportRole;
    match support.role() {
        WorthQueryCapabilitySupportRole::DelegationTarget => {
            support.posture() == WorthQueryCapabilityObservationPosture::Active
        }
        WorthQueryCapabilitySupportRole::ElevationUpperBound => {
            support.posture() == WorthQueryCapabilityObservationPosture::UpperBound
                && support.request().resource() == authority.request().resource()
                && support.request().capability_identity()
                    == authority.request().capability_identity()
                && support.capability_authority_identity()
                    == authority.capability_authority_identity()
                && support.grant() == authority.grant()
        }
    }
}

mod coordination;
