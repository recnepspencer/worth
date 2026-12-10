//! Scoped invariants: a named rule over the rows of one table that a
//! changed row reaches — the row itself, its owner's children, its
//! disclosure partition or the whole table. The spine decides every one
//! on every movement that seals a transaction (a commit, a merge, a pick,
//! a revert, an adoption, a program transition), reading the scope through
//! the transaction's tracked draft, so the writer fence re-proves every
//! row a rule relied on before it rebases the commit onto a moved head.

use std::fmt;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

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
/// scope and, for each aspect the invariant reads, its fields when present.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopedRow {
    pub entity: EntityId,
    pub scope: ScopeKey,
    pub aspects: Vec<Option<Vec<Value>>>,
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

    pub fn name(&self) -> &'static str {
        self.name
    }
}
