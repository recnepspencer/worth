//! Branch policies: the quality gates every movement of a governed branch
//! must pass and the approval rules a merge into it must meet. A branch
//! rule names the policy its branches are governed by; the policy, each
//! gate and each approval rule are persisted by the digest of their names.

use worth_authz::{AbilityId, BranchPolicyId, Bypass, GateId, QuorumExpr, RuleId};
use worth_id::{ScopeKey, TableId};

use super::BranchGateDecl;
use crate::names::name_digest;
use crate::{FieldRef, FieldType, WorthEntity};

/// When an approval rule applies to a merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApprovalTrigger {
    /// Every merge that lands anything.
    Always,
    /// A merge changing any row of the entity stored in this table.
    TouchedEntity(TableId),
    /// A merge changing any row placed in this disclosure scope.
    TouchedScope(ScopeKey),
    /// A merge changing this openly disclosed field of an entity's rows:
    /// the entity's table and the field's declared position.
    TouchedOpenField { table: TableId, field: u16 },
}

impl ApprovalTrigger {
    /// A merge changing any row of `E`.
    pub const fn entity<E: WorthEntity>() -> Self {
        Self::TouchedEntity(E::ENTITY.table())
    }

    /// A merge changing field `field` of any row of `E`, which must be
    /// disclosed whenever its row is.
    pub const fn field<E: WorthEntity, T: FieldType, const I: u16>(
        field: FieldRef<E, T, I>,
    ) -> Self {
        Self::TouchedOpenField {
            table: E::ENTITY.table(),
            field: field.position(),
        }
    }
}

/// One approval rule: when it applies, and the quorum it then demands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApprovalRule {
    name: &'static str,
    trigger: ApprovalTrigger,
    quorum: QuorumExpr,
    bypass: Bypass,
}

impl ApprovalRule {
    pub const fn new(name: &'static str, trigger: ApprovalTrigger, quorum: QuorumExpr) -> Self {
        Self {
            name,
            trigger,
            quorum,
            bypass: Bypass::Never,
        }
    }

    /// A merge short of the quorum lands anyway for a principal holding
    /// the domain ability in slot `ability` on the target; the bypass is
    /// recorded on the merge commit.
    pub const fn bypassable_by(self, ability: AbilityId) -> Self {
        Self {
            bypass: Bypass::By(ability),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn id(&self) -> RuleId {
        RuleId::new(name_digest(self.name))
    }

    pub const fn trigger(&self) -> ApprovalTrigger {
        self.trigger
    }

    pub const fn quorum(&self) -> QuorumExpr {
        self.quorum
    }

    pub const fn bypass(&self) -> Bypass {
        self.bypass
    }
}

/// One branch policy.
#[derive(Clone, Copy, Debug)]
pub struct BranchPolicyDecl {
    name: &'static str,
    gates: &'static [BranchGateDecl],
    approvals: &'static [ApprovalRule],
}

impl BranchPolicyDecl {
    pub const fn new(
        name: &'static str,
        gates: &'static [BranchGateDecl],
        approvals: &'static [ApprovalRule],
    ) -> Self {
        Self {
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
