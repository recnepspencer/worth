//! Branch policies: the quality gates and approval rules a program attaches
//! to a branch through the policy its protection names. A gate is a
//! predicate over one declared scope of the rows a movement leaves on its
//! target; the spine decides every gate of the target's policy on every
//! movement of the target's ref (a commit, a merge, a fast-forward, a pick,
//! a revert, an undo, a redo, an adoption, a firing, a reconcile, a
//! transition), reading the scope through the movement's tracked draft
//! where it seals one and under the writer lock where it only moves the
//! ref. An approval rule names what part of a merge's diff triggers it and
//! the quorum it then demands.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{BranchPolicyId, BranchProtection, Bypass, QuorumExpr, RuleId};
use worth_id::{SchemaAspectId, ScopeKey, TableId};

use super::{GateDecl, RelationDecl};

/// What part of a merge's diff triggers an approval rule.
///
/// Table and scope rules follow the endpoints requiring authorization.
/// Automatic detach on a `target_ability` relation does not touch the
/// surviving endpoint for approval. Govern a shared target's deletion
/// on its own table or scope.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ApprovalTouch {
    /// Every merge that lands anything.
    Always,
    /// A merge touching a row of the table.
    Table(TableId),
    /// A merge touching a row placed in the disclosure scope.
    Scope(ScopeKey),
    /// A change to a bundled application aspect, including a set member.
    /// A relation with the same numeric identifier does not qualify.
    Aspect(SchemaAspectId),
}

/// One approval rule: when it triggers, and the quorum it then demands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApprovalDecl {
    id: RuleId,
    touch: ApprovalTouch,
    quorum: QuorumExpr,
    bypass: Bypass,
}

impl ApprovalDecl {
    pub fn new(id: RuleId, touch: ApprovalTouch, quorum: QuorumExpr) -> Self {
        Self {
            id,
            touch,
            quorum,
            bypass: Bypass::Never,
        }
    }

    /// Who may land a merge short of this rule's quorum.
    #[must_use]
    pub fn bypassable_by(mut self, bypass: Bypass) -> Self {
        self.bypass = bypass;
        self
    }

    pub fn id(&self) -> RuleId {
        self.id
    }

    pub fn touch(&self) -> ApprovalTouch {
        self.touch
    }

    pub fn quorum(&self) -> QuorumExpr {
        self.quorum
    }

    pub fn bypass(&self) -> Bypass {
        self.bypass
    }
}

/// One standing index selected by a compiled reference gate. The partition
/// belongs to the referencing class, even for a foreign target.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StandingField {
    pub table: TableId,
    pub source: SchemaAspectId,
    pub standing: SchemaAspectId,
    pub owner: Option<TableId>,
    pub clear: bool,
}

/// A reference gate has no row callback or changed-scope selector.
#[derive(Clone)]
pub enum PolicyGate {
    Rows(GateDecl),
    References(worth_authz::GateId, Vec<StandingField>),
}

impl PolicyGate {
    pub fn id(&self) -> worth_authz::GateId {
        match self {
            Self::Rows(rule) => rule.id(),
            Self::References(id, _) => *id,
        }
    }
}

/// One branch policy: the gates every movement of a governed branch must
/// pass and the approvals a merge into it must gather.
#[derive(Clone)]
pub struct BranchPolicyDecl {
    fresh: bool,
    id: BranchPolicyId,
    gates: Vec<PolicyGate>,
    approvals: Vec<ApprovalDecl>,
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

    pub fn new(id: BranchPolicyId) -> Self {
        Self {
            fresh: false,
            id,
            gates: Vec::new(),
            approvals: Vec::new(),
        }
    }

    #[must_use]
    pub fn gate(mut self, gate: GateDecl) -> Self {
        self.gates.push(PolicyGate::Rows(gate));
        self
    }

    #[must_use]
    pub fn reference_gate(mut self, id: worth_authz::GateId, fields: Vec<StandingField>) -> Self {
        self.gates.push(PolicyGate::References(id, fields));
        self
    }

    #[must_use]
    pub fn approval(mut self, approval: ApprovalDecl) -> Self {
        self.approvals.push(approval);
        self
    }

    pub fn id(&self) -> BranchPolicyId {
        self.id
    }

    pub fn gates(&self) -> &[PolicyGate] {
        &self.gates
    }

    pub fn approvals(&self) -> &[ApprovalDecl] {
        &self.approvals
    }

    /// `recorded` as this policy enforces it. Only a merge gathers
    /// approvals, so a policy that asks for any also closes the branch to
    /// every change that lands without one.
    pub fn enforced(&self, recorded: BranchProtection) -> BranchProtection {
        if self.approvals.is_empty() {
            recorded
        } else {
            recorded.forbid_direct_writes()
        }
    }
}

/// Every gate reads only what it may ([`GateDecl::validate`]), and no
/// policy declares one gate or approval rule twice.
pub fn validate_policies(
    policies: &BTreeMap<BranchPolicyId, BranchPolicyDecl>,
    aspects: &BTreeMap<SchemaAspectId, super::AspectDecl>,
    tables: &BTreeSet<TableId>,
    relations: &BTreeMap<u32, RelationDecl>,
) -> Result<(), crate::Error> {
    use crate::Error;
    let aspect = |id: &SchemaAspectId| aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for policy in policies.values() {
        let mut gates = BTreeSet::new();
        for gate in &policy.gates {
            if !gates.insert(gate.id()) {
                return Err(Error::Schema("a branch policy declares one gate twice"));
            }
            match gate {
                PolicyGate::Rows(rows) => rows.validate(tables, aspects, relations)?,
                PolicyGate::References(_, fields) => {
                    for field in fields {
                        if aspect(&field.source)?.table() != field.table
                            || aspect(&field.standing)?.table() != field.table
                        {
                            return Err(Error::Schema(
                                "reference gate aspect belongs to another table",
                            ));
                        }
                    }
                }
            }
        }
        let mut rules = BTreeSet::new();
        for approval in &policy.approvals {
            if !rules.insert(approval.id) {
                return Err(Error::Schema(
                    "a branch policy declares one approval rule twice",
                ));
            }
            match approval.touch {
                ApprovalTouch::Table(table) if !tables.contains(&table) => {
                    return Err(Error::UnknownTable(table))
                }
                ApprovalTouch::Aspect(id) => {
                    aspect(&id)?;
                }
                ApprovalTouch::Always | ApprovalTouch::Table(_) | ApprovalTouch::Scope(_) => {}
            }
        }
    }
    Ok(())
}
