//! Scoped invariants: a named rule over the rows of one table that a
//! changed row reaches — the row itself, its owner's children, its
//! disclosure partition or the whole table — and, along each path of
//! relations it follows, the rows each row of the scope reaches there. The spine decides every one
//! on every movement that seals a transaction (a commit, a merge, a pick,
//! a revert, an adoption, a program transition), reading the scope through
//! the transaction's tracked draft, so the writer fence re-proves every
//! row a rule relied on before it rebases the commit onto a moved head.

mod changes;
pub(crate) use changes::ChangeCheck;
pub use changes::{ChangeInputs, InvariantChanges};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

use super::{AspectDecl, RelationDecl, WalkDirection};
use crate::Error;

/// The rows one check of a scoped invariant reads.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum InvariantScope {
    /// One row.
    Row(EntityId),
    /// Every owned child of one parent, over the invariant's owner edge.
    ChildrenOf(EntityId),
    /// Every row of the table placed in one disclosure scope.
    Partition(ScopeKey),
    /// Every row of the table.
    Table,
    /// The rows of the table a gated movement changed that stand after
    /// it: a gate's incremental scope. An invariant decides the scope
    /// each changed key reaches instead, so it never chooses this one.
    Changed,
}

/// The most hops a followed path takes.
pub const MAX_FOLLOW_HOPS: usize = 4;

/// The most rows one walk along a followed path enters, the row it
/// starts from included. A check that would read more is refused, never
/// decided over a truncated neighbourhood.
pub const MAX_FOLLOW_NODES: usize = 256;

/// A row a movement changed, where it stood before the movement or where
/// it stands after: its disclosure scope and, for an owned row, its parent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChangedRow {
    pub entity: EntityId,
    pub scope: ScopeKey,
    pub parent: Option<EntityId>,
}

/// One row of a scope as a check reads it: its identity, its disclosure
/// scope, for each aspect the check reads its fields when present, for
/// each path the invariant follows (in declaration order) the rows it
/// reaches at the path's end, read the same way, and for a gate how it
/// stood before the movement. A reached row carries no rows of its own.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopedRow {
    pub entity: EntityId,
    pub scope: ScopeKey,
    pub aspects: Vec<Option<Vec<Value>>>,
    pub neighbors: Vec<Vec<ScopedRow>>,
    /// How a gate's row stood before the movement; `None` for an
    /// invariant's row, which decides only the rows a movement leaves.
    pub before: Option<RowBefore>,
    /// The movement deleted the row: a gate's changed-rows scope reads it
    /// as it stood (`before`), with no `aspects` after. Never set on an
    /// invariant's row.
    pub deleted: bool,
}

/// How a row a gate reads stood on the head before the movement.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowBefore {
    /// The movement left the row as it was.
    Unchanged,
    /// The row did not stand before: the movement created it, or, for a
    /// partition scope, brought it in from another partition.
    Absent,
    /// The row as it stood: its disclosure scope and the aspects read.
    Stood {
        scope: ScopeKey,
        aspects: Vec<Option<Vec<Value>>>,
    },
}

/// One hop of a followed path: `Out` to the targets of each row's edges
/// of `relation`, `In` to the sources of the edges arriving at it, into
/// rows of `table`.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FollowHop {
    pub relation: u32,
    pub direction: WalkDirection,
    pub table: TableId,
}

/// A path of relations an invariant reads along: from each row of its
/// scope, hop by hop, to the rows the hops compose to at its end, of which
/// the check reads `reads`. Each walk enters at most [`MAX_FOLLOW_NODES`]
/// rows. The spine re-decides a row whenever an edge of the path at any
/// hop it reaches is added or removed, and whenever a row it reaches at
/// the path's end changes, over the graph before and after the movement.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantFollow {
    pub hops: Vec<FollowHop>,
    pub reads: Vec<SchemaAspectId>,
}

impl InvariantFollow {
    /// The table of the rows the path reaches.
    pub fn table(&self) -> Option<TableId> {
        self.hops.last().map(|hop| hop.table)
    }

    /// Each hop as a walk takes it.
    pub(crate) fn route(&self) -> Vec<(u32, WalkDirection)> {
        (self.hops.iter())
            .map(|hop| (hop.relation, hop.direction))
            .collect()
    }
}

/// Why a scoped invariant refused: the message its check gave.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantRefusal(pub String);

impl fmt::Display for InvariantRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Chooses the scope a changed row reaches, from its key alone.
pub(crate) type ScopePrepare =
    Arc<dyn Fn(ChangedRow) -> Result<InvariantScope, InvariantRefusal> + Send + Sync>;

/// Decides one scope over the rows it holds, in id order.
pub(crate) type ScopeCheck =
    Arc<dyn Fn(InvariantScope, &[ScopedRow]) -> Result<(), InvariantRefusal> + Send + Sync>;

/// The edge an owned table's rows hang from their parent by, and the
/// aspect each child records its parent in.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnerEdge {
    pub relation: u32,
    pub parent: SchemaAspectId,
}

/// A named invariant over rows of one table.
#[derive(Clone)]
pub struct InvariantDecl {
    pub(crate) name: &'static str,
    pub(crate) table: TableId,
    pub(crate) reads: Vec<SchemaAspectId>,
    pub(crate) owner: Option<OwnerEdge>,
    pub(crate) follows: Vec<InvariantFollow>,
    pub(crate) input: InvariantInput,
}

#[derive(Clone)]
pub(crate) enum InvariantInput {
    Changes {
        inputs: ChangeInputs,
        check: ChangeCheck,
    },
    Rows {
        prepare: ScopePrepare,
        check: ScopeCheck,
    },
    Nonnegative(SchemaAspectId),
}

impl InvariantDecl {
    /// Invariant `name` over rows of `table`, reading `reads` of each row
    /// in its scope: `prepare` maps each changed row to the scope it
    /// reaches, and `check` decides each distinct scope once.
    pub fn new(
        (name, table): (&'static str, TableId),
        reads: &[SchemaAspectId],
        prepare: impl Fn(ChangedRow) -> Result<InvariantScope, InvariantRefusal> + Send + Sync + 'static,
        check: impl Fn(InvariantScope, &[ScopedRow]) -> Result<(), InvariantRefusal>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            name,
            table,
            reads: reads.to_vec(),
            owner: None,
            follows: Vec::new(),
            input: InvariantInput::Rows {
                prepare: Arc::new(prepare),
                check: Arc::new(check),
            },
        }
    }

    /// The installed group sum must be at least zero in every affected bucket.
    pub fn nonnegative(name: &'static str, table: TableId, aspect: SchemaAspectId) -> Self {
        Self {
            name,
            table,
            reads: Vec::new(),
            owner: None,
            follows: Vec::new(),
            input: InvariantInput::Nonnegative(aspect),
        }
    }

    /// The table's rows are owned over `owner`: a changed row names its
    /// parent, and a children scope reads the parent's owned rows.
    #[must_use]
    pub fn owned(mut self, owner: OwnerEdge) -> Self {
        self.owner = Some(owner);
        self
    }

    /// The check also reads along `follow`; each scoped row carries the
    /// neighbours it reaches there, after those of earlier follows.
    #[must_use]
    pub fn follows(mut self, follow: InvariantFollow) -> Self {
        self.follows.push(follow);
        self
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Refuses a declaration the spine could not decide: a table, aspect,
    /// owner edge or followed relation that is undeclared or joins other
    /// tables, a path of no hops or more than [`MAX_FOLLOW_HOPS`], a hop
    /// followed both ways at once, or one path followed twice.
    pub(super) fn validate(
        &self,
        tables: &BTreeSet<TableId>,
        aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
        relations: &BTreeMap<u32, RelationDecl>,
    ) -> Result<(), Error> {
        let reads_of = |table: TableId, reads: &[SchemaAspectId]| {
            for read in reads {
                let decl = aspects.get(read).ok_or(Error::UnknownAspect(*read))?;
                if decl.table() != table {
                    return Err(Error::Schema(
                        "an invariant reads an aspect of another table",
                    ));
                }
            }
            Ok(())
        };
        if !tables.contains(&self.table) {
            return Err(Error::UnknownTable(self.table));
        }
        if let InvariantInput::Changes { inputs, .. } = &self.input {
            if self.owner.is_some() || !self.follows.is_empty() {
                return Err(Error::Schema("a changed-row rule declares its own watches"));
            }
            for (&table, reads) in inputs.watched.iter().chain(&inputs.reads) {
                if !tables.contains(&table) {
                    return Err(Error::UnknownTable(table));
                }
                reads_of(table, reads)?;
            }
            for (&kind, &endpoints) in &inputs.links {
                let relation = relations.get(&kind).ok_or(Error::UnknownRelation(kind))?;
                if (relation.from, relation.to) != endpoints {
                    return Err(Error::Schema(
                        "changed links must match the declared endpoints",
                    ));
                }
            }
        }
        reads_of(self.table, &self.reads)?;
        if let Some(owner) = self.owner {
            let edge = relations.get(&owner.relation);
            let parent = (aspects.get(&owner.parent)).ok_or(Error::UnknownAspect(owner.parent))?;
            if edge.is_none_or(|edge| edge.to != self.table) || parent.table() != self.table {
                return Err(Error::Schema(
                    "an owned invariant names an edge into its table and a parent aspect of it",
                ));
            }
        }
        let mut followed = BTreeSet::new();
        for follow in &self.follows {
            if !(1..=MAX_FOLLOW_HOPS).contains(&follow.hops.len()) {
                return Err(Error::Schema("an invariant follows a path of 1 to 4 hops"));
            }
            let mut from = self.table;
            for hop in &follow.hops {
                let relation =
                    (relations.get(&hop.relation)).ok_or(Error::UnknownRelation(hop.relation))?;
                let joins = match hop.direction {
                    WalkDirection::Out => (relation.from, relation.to),
                    WalkDirection::In => (relation.to, relation.from),
                    WalkDirection::Both => return Err(Error::Schema(
                        "an invariant follows each hop one way; follow it out and in separately",
                    )),
                };
                if joins != (from, hop.table) {
                    return Err(Error::Schema(
                        "an invariant follows each hop from the table the path stands on to the next",
                    ));
                }
                from = hop.table;
            }
            if !followed.insert(follow.route()) {
                return Err(Error::Schema("an invariant follows one path twice"));
            }
            reads_of(from, &follow.reads)?;
        }
        Ok(())
    }
}
