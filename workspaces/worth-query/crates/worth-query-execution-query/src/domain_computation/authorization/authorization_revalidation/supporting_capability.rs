//! Revalidation of the supporting capability carried by a commit basis.

use crate::domain_computation::authorization::fork_ceiling::GovernedCapabilityObservation;

use crate::domain_computation::authorization::{
    WorthQueryCapabilitySupportCommitBasis, WorthQueryRetainedCapabilityRequest,
    WorthQueryRetainedCapabilitySupport,
};

trait CapabilitySupportRevalidation {
    fn decision(
        &self,
    ) -> &crate::domain_computation::authorization::WorthQueryAuthorizationDecisionFact;
    fn capability_authority_identity(&self) -> &str;
    fn grant(&self) -> worth_relational::facade::identity::EntityId;
    fn request(&self) -> &WorthQueryRetainedCapabilityRequest;
    fn posture(&self) -> crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture;
}

macro_rules! impl_support_revalidation {
    ($support:ty) => {
        impl CapabilitySupportRevalidation for $support {
            fn decision(&self) -> &crate::domain_computation::authorization::WorthQueryAuthorizationDecisionFact {
                self.decision()
            }

            fn capability_authority_identity(&self) -> &str {
                self.capability_authority_identity()
            }

            fn grant(&self) -> worth_relational::facade::identity::EntityId {
                self.grant()
            }

            fn request(&self) -> &WorthQueryRetainedCapabilityRequest {
                self.request()
            }

            fn posture(&self) -> crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationPosture {
                self.posture()
            }
        }
    };
}

impl_support_revalidation!(WorthQueryCapabilitySupportCommitBasis);
impl_support_revalidation!(WorthQueryRetainedCapabilitySupport);

mod coordination;
