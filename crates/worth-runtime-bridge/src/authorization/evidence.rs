use worth_signal::facade::{
    SignalAuthorizationDecision, SignalAuthorizationDecisionEvidence,
    SignalAuthorizationEvaluationCounters,
};

use super::{BridgeAuthorizationCorrespondenceIdentity, BridgeAuthorizationRuleDecisionEvidence};

/// A Signal decision reached through Bridge's sealed Relational observation path.
pub struct BridgeAuthorizationDecisionEvidence(SignalAuthorizationDecisionEvidence);

impl BridgeAuthorizationDecisionEvidence {
    pub(super) fn from_signal(signal: SignalAuthorizationDecisionEvidence) -> Self {
        Self(signal)
    }

    pub const fn correspondence(&self) -> BridgeAuthorizationCorrespondenceIdentity {
        self.0.policy_identity()
    }

    pub const fn dependency_identity(&self) -> &[u8; 32] {
        self.0.dependency_identity()
    }

    pub const fn decision(&self) -> SignalAuthorizationDecision {
        self.0.decision()
    }

    pub const fn is_allowed(&self) -> bool {
        matches!(self.decision(), SignalAuthorizationDecision::Allowed)
    }

    pub const fn counters(&self) -> SignalAuthorizationEvaluationCounters {
        self.0.counters()
    }

    pub fn rule_decisions(&self) -> &[BridgeAuthorizationRuleDecisionEvidence] {
        self.0.rule_decisions()
    }

    pub(super) fn signal(&self) -> &SignalAuthorizationDecisionEvidence {
        &self.0
    }
}
