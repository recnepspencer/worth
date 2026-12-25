//! One quality gate: a predicate over one declared scope of the rows a
//! ref movement leaves, and what it may read beyond them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{Bypass, GateId};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};

use super::invariant::{
    InvariantFollow, InvariantReads, InvariantRefusal, InvariantScope, OwnerEdge, ScopedRow,
};
use super::{AspectDecl, Error, RelationDecl, WalkDirection};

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
    /// The home clock sampled for this decision, shared by scope and witnesses.
    pub now: worth_value::Timestamp,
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
    follows: Vec<InvariantFollow>,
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
            follows: Vec::new(),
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

    /// The gate also reads the public projections `follow` reaches from
    /// each row of its scope, after those of earlier follows. A movement
    /// that changes one reaches the row again as a changed subject.
    #[must_use]
    pub fn follows(mut self, follow: InvariantFollow) -> Self {
        self.follows.push(follow);
        self
    }

    pub fn followed(&self) -> &[InvariantFollow] {
        &self.follows
    }

    /// Refuses a gate that reads its own scope through another table's
    /// aspect or owner edge, or a followed row beyond its public
    /// projections. A gate's verdict reaches whoever moves the ref, so it
    /// may turn on another owner's row only where that owner released it:
    /// each edge of a path belongs to the gate's own row or to the
    /// projected one, whose projection releases that it is there.
    pub(crate) fn validate(
        &self,
        tables: &BTreeSet<TableId>,
        aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
        relations: &BTreeMap<u32, RelationDecl>,
    ) -> Result<(), Error> {
        let aspect = |id: &SchemaAspectId| aspects.get(id).ok_or(Error::UnknownAspect(*id));
        if !tables.contains(&self.table) {
            return Err(Error::UnknownTable(self.table));
        }
        for read in &self.reads {
            if aspect(read)?.table() != self.table {
                return Err(Error::Schema("a gate reads an aspect of another table"));
            }
        }
        if let Some(owner) = self.owner
            && aspect(&owner.parent)?.table() != self.table
        {
            return Err(Error::Schema(
                "an owned gate names a parent aspect of its own table",
            ));
        }
        InvariantReads {
            table: self.table,
            reads: &[],
            owner: None,
            follows: &self.follows,
            changes: None,
        }
        .validate(tables, aspects, relations)?;
        for follow in &self.follows {
            for (at, hop) in follow.hops.iter().enumerate() {
                let relation =
                    (relations.get(&hop.relation)).ok_or(Error::UnknownRelation(hop.relation))?;
                let holder = match hop.direction {
                    WalkDirection::Out => at,
                    WalkDirection::In | WalkDirection::Both => at + 1,
                };
                if !(holder == 0 || holder == follow.hops.len())
                    || !relation.disclosed_with_source(aspects)
                {
                    return Err(Error::Schema(
                        "a gate follows only links its own row or the projected row holds",
                    ));
                }
            }
            let mut projected = !follow.reads.is_empty();
            for read in &follow.reads {
                projected &= aspect(read)?.projection_identity().is_some();
            }
            if !projected {
                return Err(Error::Schema(
                    "a gate reads only public projections of a followed row",
                ));
            }
        }
        Ok(())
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
