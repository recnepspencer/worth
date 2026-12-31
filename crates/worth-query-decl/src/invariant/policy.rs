//! Branch policies: the quality gates every movement of a governed branch
//! must pass and the approval rules a merge into it must meet. A branch
//! rule names the policy its branches are governed by; the policy, each
//! gate and each approval rule are persisted by the digest of their names.

use super::BranchGateDecl;
use crate::decl::ApprovalRule;
use crate::names::name_digest;
use worth_authz::{BranchPolicyId, GateId};

/// One branch policy.
#[derive(Clone, Copy, Debug)]
pub struct BranchPolicyDecl {
    fresh: bool,
    name: &'static str,
    gates: &'static [BranchGateDecl],
    approvals: &'static [ApprovalRule],
}

impl BranchPolicyDecl {
    /// Every publication into this branch needs a proof for its full intent.
    #[must_use]
    pub const fn require_fresh_auth(mut self) -> Self {
        self.fresh = true;
        self
    }

    pub const fn requires_fresh_auth(&self) -> bool {
        self.fresh
    }

    pub const fn new(
        name: &'static str,
        gates: &'static [BranchGateDecl],
        approvals: &'static [ApprovalRule],
    ) -> Self {
        Self {
            fresh: false,
            name,
            gates,
            approvals,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn id(&self) -> BranchPolicyId {
        BranchPolicyId::new(name_digest(self.name))
    }

    pub const fn gates(&self) -> &'static [BranchGateDecl] {
        self.gates
    }

    pub const fn approvals(&self) -> &'static [ApprovalRule] {
        self.approvals
    }
}

impl BranchGateDecl {
    pub const fn id(&self) -> GateId {
        GateId::new(name_digest(self.name()))
    }
}

/// A declared branch policy, named by a branch rule's `policy = P`.
// v2-guard: law-trait
pub trait WorthBranchPolicy: 'static {
    const POLICY: BranchPolicyDecl;
}
