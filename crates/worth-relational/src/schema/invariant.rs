//! Scoped invariants: a named rule over the rows of one table that a
//! changed row reaches — the row itself, its owner's children, its
//! disclosure partition or the whole table — and, along each relation it
//! follows, every row of the scope's neighbours. The spine decides every one
//! on every movement that seals a transaction (a commit, a merge, a pick,
//! a revert, an adoption, a program transition), reading the scope through
//! the transaction's tracked draft, so the writer fence re-proves every
//! row a rule relied on before it rebases the commit onto a moved head.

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
}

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
/// scope, for each aspect the invariant reads its fields when present, and
/// for each relation the invariant follows (in declaration order) the
/// neighbours it reaches, read the same way. A neighbour follows nothing.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopedRow {
    pub entity: EntityId,
    pub scope: ScopeKey,
    pub aspects: Vec<Option<Vec<Value>>>,
    pub neighbors: Vec<Vec<ScopedRow>>,
}

/// A relation an invariant reads along, one hop from each row of its
/// scope: `Out` to the targets of the row's edges, `In` to the sources of
/// edges arriving at it. The neighbours live in `table`, and the check
/// reads `reads` of each. The spine re-decides a row whenever one of its
/// edges of `relation` is added or removed, and whenever a row it reaches
/// along `relation` changes, before or after the movement.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvariantFollow {
    pub relation: u32,
    pub direction: WalkDirection,
    pub table: TableId,
    pub reads: Vec<SchemaAspectId>,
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
    pub(crate) prepare: ScopePrepare,
    pub(crate) check: ScopeCheck,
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
            prepare: Arc::new(prepare),
            check: Arc::new(check),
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
    /// tables, a relation followed both ways at once or twice one way.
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
            let relation =
                (relations.get(&follow.relation)).ok_or(Error::UnknownRelation(follow.relation))?;
            let joins =
                match follow.direction {
                    WalkDirection::Out => (relation.from, relation.to),
                    WalkDirection::In => (relation.to, relation.from),
                    WalkDirection::Both => return Err(Error::Schema(
                        "an invariant follows a relation one way; follow it out and in separately",
                    )),
                };
            if joins != (self.table, follow.table) {
                return Err(Error::Schema(
                    "an invariant follows a relation from its own table to the neighbours' table",
                ));
            }
            if !followed.insert((follow.relation, follow.direction == WalkDirection::Out)) {
                return Err(Error::Schema(
                    "an invariant follows one relation the same way twice",
                ));
            }
            reads_of(follow.table, &follow.reads)?;
        }
        Ok(())
    }
}
