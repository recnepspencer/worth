//! The operation owner lends only the capability decision transitions.

use super::{
    WorthQueryAuthorizationDecisionFact, WorthQueryRetainedCapabilityAuthorization,
    WorthQueryRetainedCapabilitySupport, WorthQueryRuntimeTimeSample,
};
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;
use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::EntityId;

pub struct CapabilityAuthorizationRefresh<'a>(&'a mut WorthQueryRetainedCapabilityAuthorization);

impl WorthQueryRetainedCapabilityAuthorization {
    pub fn refresh(&mut self) -> CapabilityAuthorizationRefresh<'_> {
        CapabilityAuthorizationRefresh(self)
    }
}

impl CapabilityAuthorizationRefresh<'_> {
    pub fn authorization(&self) -> &WorthQueryRetainedCapabilityAuthorization {
        self.0
    }

    pub fn replace_current_session_decision(
        &mut self,
        session: WorthQueryGraphWorkSessionIdentity,
        capability_authority_identity: &str,
        grant: EntityId,
        sample: WorthQueryRuntimeTimeSample,
        expiry: AspectValue,
        decision: WorthQueryAuthorizationDecisionFact,
    ) -> Result<(), ()> {
        self.0.replace_current_session_decision(
            session,
            capability_authority_identity,
            grant,
            sample,
            expiry,
            decision,
        )
    }

    pub fn supporting(&self) -> Option<&WorthQueryRetainedCapabilitySupport> {
        self.0.supporting()
    }

    pub fn replace_supporting_decision(
        &mut self,
        session: WorthQueryGraphWorkSessionIdentity,
        sample: WorthQueryRuntimeTimeSample,
        decision: WorthQueryAuthorizationDecisionFact,
    ) -> Result<(), ()> {
        self.0
            .supporting_mut()
            .ok_or(())?
            .replace_current_session(session, sample, decision)
    }
}
