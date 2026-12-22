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
use std::sync::Arc;

use worth_authz::{BranchPolicyId, BranchProtection, Bypass, GateId, QuorumExpr, RuleId};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, ScopeKey, TableId};

use super::invariant::{InvariantRefusal, InvariantScope, OwnerEdge, ScopedRow};

/// How a branch's ref moves.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RefMove {
    /// A commit sealed on the branch: an action, a pick, a reapplied
    /// merge, an adoption, a firing, a reconcile or a program transition.
    Commit,
    /// A merge commit.
    Merge,
    /// The ref moves forward to the source head; no commit is made.
    FastForward,
    /// An undo or a redo: the ref moves to a commit it already has.
    Rewind,
    /// A commit sealed on the branch that reverts an earlier one.
    Revert,
}

/// The movement a gate decides: the branch whose ref moves, how it moves,
/// the principal moving it (none for a movement bound to no principal)
/// and, for a merge, the source head and the bases it lands from — the
/// immutable facts an external attestation is keyed to.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GateLanding {
    pub target: BranchId,
    pub movement: RefMove,
    pub actor: Option<EntityId>,
    pub source_head: Option<CommitId>,
    pub bases: Vec<CommitId>,
    /// The refs the same frame edits beside the target's head.
    pub edits: worth_authz::PublicationEdits,
}

/// Chooses the one scope a gate reads for a movement.
type GatePrepare =
    Arc<dyn Fn(&GateLanding) -> Result<InvariantScope, InvariantRefusal> + Send + Sync>;

/// A private gate decision. The spine selects the public witness under disclosure.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GateRefusal {
    /// The rule could not evaluate a required field.
    pub read_failed: bool,
    pub reason: Option<&'static str>,
    pub subject: Option<EntityId>,
}

/// A physical predicate over one installed index aspect.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexQuery {
    Exact(worth_value::Value),
    All(Vec<worth_value::Value>),
    Any(Vec<worth_value::Value>),
    Range(worth_value::Value, worth_value::Value),
    /// The endpoint is inclusive. A successful seek contracts it to the first visible key.
    Neighbor {
        key: Vec<u8>,
        end: Option<Vec<u8>>,
        predecessor: bool,
        inclusive: bool,
    },
    Stab(worth_value::Value),
    Spatial(worth_ptree::Aabb),
    Overlap(worth_ptree::Aabb, ([f64; 3], [f64; 3])),
}

/// Reads beyond the changed rows. Other scopes cannot leave their boundary.
// v2-guard: plain-data
pub struct GateReads<'a> {
    pub work: &'a dyn Fn() -> u64,
    pub probe: &'a dyn Fn(SchemaAspectId, Option<EntityId>, IndexQuery) -> Option<Vec<ScopedRow>>,
    pub before: &'a dyn Fn(u32, EntityId, super::WalkDirection) -> Option<Vec<EntityId>>,
}

/// Decides a gate over the rows of its scope, in id order.
type GateCheck = Arc<
    dyn Fn(
            &GateLanding,
            InvariantScope,
            &[ScopedRow],
            Option<GateReads<'_>>,
        ) -> Result<(), GateRefusal>
        + Send
        + Sync,
>;

/// One quality gate: a predicate over one scope of one table's rows.
#[derive(Clone)]
pub struct GateDecl {
    id: GateId,
    table: TableId,
    reads: Vec<SchemaAspectId>,
    owner: Option<OwnerEdge>,
    bypass: Bypass,
    prepare: GatePrepare,
    check: GateCheck,
    reasons: &'static [&'static str],
}

impl GateDecl {
    pub fn table(&self) -> TableId {
        self.table
    }

    pub fn owner(&self) -> Option<OwnerEdge> {
        self.owner
    }

    pub fn prepare(&self, landing: &GateLanding) -> Result<InvariantScope, InvariantRefusal> {
        (self.prepare)(landing)
    }

    pub fn reads(&self) -> &[SchemaAspectId] {
        &self.reads
    }

    /// Gate `id` over rows of `table`, reading `reads` of each row of the
    /// one scope `prepare` chooses for a movement, decided by `check`.
    /// It is unbypassable until [`bypassable_by`](Self::bypassable_by).
    pub fn new(
        (id, table): (GateId, TableId),
        reads: &[SchemaAspectId],
        prepare: impl Fn(&GateLanding) -> Result<InvariantScope, InvariantRefusal>
            + Send
            + Sync
            + 'static,
        check: impl Fn(
                &GateLanding,
                InvariantScope,
                &[ScopedRow],
                Option<GateReads<'_>>,
            ) -> Result<(), GateRefusal>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            id,
            table,
            reads: reads.to_vec(),
            owner: None,
            bypass: Bypass::Never,
            prepare: Arc::new(prepare),
            check: Arc::new(check),
            reasons: &[],
        }
    }

    /// The public schema tags this gate may disclose to every caller.
    #[must_use]
    pub fn reasons(mut self, reasons: &'static [&'static str]) -> Self {
        self.reasons = reasons;
        self
    }

    /// Only the declared spelling crosses the policy boundary, even
    /// for a callback supplied directly to the relational API.
    pub fn check(
        &self,
        landing: &GateLanding,
        scope: InvariantScope,
        rows: &[ScopedRow],
        reads: Option<GateReads<'_>>,
    ) -> Result<(), GateRefusal> {
        (self.check)(landing, scope, rows, reads).map_err(|refusal| {
            let tag = self
                .reasons
                .iter()
                .copied()
                .find(|tag| !tag.is_empty() && Some(*tag) == refusal.reason);
            GateRefusal {
                reason: tag,
                ..refusal
            }
        })
    }

    /// The table's rows are owned over `owner`, so a children scope reads
    /// a parent's owned rows.
    #[must_use]
    pub fn owned(mut self, owner: OwnerEdge) -> Self {
        self.owner = Some(owner);
        self
    }

    /// Who may land a movement this gate refuses.
    #[must_use]
    pub fn bypassable_by(mut self, bypass: Bypass) -> Self {
        self.bypass = bypass;
        self
    }

    pub fn id(&self) -> GateId {
        self.id
    }

    pub fn bypass(&self) -> Bypass {
        self.bypass
    }
}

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

/// One branch policy: the gates every movement of a governed branch must
/// pass and the approvals a merge into it must gather.
#[derive(Clone)]
pub struct BranchPolicyDecl {
    fresh: bool,
    id: BranchPolicyId,
    gates: Vec<GateDecl>,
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
        self.gates.push(gate);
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

    pub fn gates(&self) -> &[GateDecl] {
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

/// Every gate reads aspects of its own table, an owned gate names an edge
/// into it, and no policy declares one gate or approval rule twice.
pub fn validate_policies(
    policies: &BTreeMap<BranchPolicyId, BranchPolicyDecl>,
    aspects: &BTreeMap<SchemaAspectId, super::AspectDecl>,
    tables: &BTreeSet<TableId>,
) -> Result<(), crate::Error> {
    use crate::Error;
    let aspect = |id: &SchemaAspectId| aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for policy in policies.values() {
        let mut gates = BTreeSet::new();
        for gate in &policy.gates {
            if !gates.insert(gate.id) {
                return Err(Error::Schema("a branch policy declares one gate twice"));
            }
            if !tables.contains(&gate.table) {
                return Err(Error::UnknownTable(gate.table));
            }
            for read in &gate.reads {
                if aspect(read)?.table() != gate.table {
                    return Err(Error::Schema("a gate reads an aspect of another table"));
                }
            }
            if let Some(owner) = gate.owner
                && aspect(&owner.parent)?.table() != gate.table
            {
                return Err(Error::Schema(
                    "an owned gate names a parent aspect of its own table",
                ));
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
