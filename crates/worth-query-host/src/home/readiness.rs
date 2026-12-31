//! Encapsulated approval proposal and readiness for a branch or action proposal.

use worth_authz::{GateId, IntentDigest, RuleId};
use worth_merge::ApprovalDigest;
use worth_relational::GateReadiness;

/// An opaque approval proposal sealing the exact action or branch plan
/// reviewers vote on.
#[derive(Clone, Debug)]
pub struct ApprovalProposal(pub(crate) worth_home::ApprovalProposal);

impl ApprovalProposal {
    pub(crate) fn new(inner: worth_home::ApprovalProposal) -> Self {
        Self(inner)
    }

    pub(crate) fn inner(&self) -> &worth_home::ApprovalProposal {
        &self.0
    }

    /// Canonical digest identifying this exact proposal.
    pub fn digest(&self) -> ApprovalDigest {
        self.0.digest()
    }

    /// Intent digest covered by fresh-auth step-up proofs for this proposal.
    pub fn intent(&self) -> IntentDigest {
        self.0.intent()
    }
}

/// Disclosed gates, approval clauses and fresh-auth requirements for a proposal.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApprovalReadiness(pub(crate) worth_home::ApprovalReadiness);

impl ApprovalReadiness {
    pub(crate) fn new(inner: worth_home::ApprovalReadiness) -> Self {
        Self(inner)
    }

    /// True when no disclosed gate fails and no approval clause is unmet.
    pub fn is_ready(&self) -> bool {
        self.0.gates.iter().all(|(_, g)| *g != GateReadiness::Fail)
            && self
                .0
                .approvals
                .iter()
                .all(|(_, p)| p.verdict != GateReadiness::Fail)
    }

    /// Whether the proposed lander is distinct from every disclosed contributor
    /// on a fully known, linear, unreplayed source history.
    pub fn independent_publisher(&self) -> bool {
        self.0.independent_publisher
    }

    /// Whether landing this proposal requires a fresh-auth proof.
    pub fn require_fresh_auth(&self) -> bool {
        self.0.require_fresh_auth
    }

    /// Disclosed gates currently failing.
    pub fn failed_gates(&self) -> Vec<GateId> {
        self.0
            .gates
            .iter()
            .filter_map(|(id, verdict)| (*verdict == GateReadiness::Fail).then_some(*id))
            .collect()
    }

    /// Approval rules whose quorum is currently unmet.
    pub fn unmet_rules(&self) -> Vec<RuleId> {
        self.0
            .approvals
            .iter()
            .filter_map(|(id, progress)| (progress.verdict == GateReadiness::Fail).then_some(*id))
            .collect()
    }
}
