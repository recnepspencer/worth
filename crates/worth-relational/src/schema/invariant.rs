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
pub use changes::InvariantChanges;

use std::sync::Arc;

use super::{
    ChangeInputs, ChangedRow, InvariantFollow, InvariantRefusal, InvariantScope, OwnerEdge,
    ScopedRow,
};
use worth_id::{SchemaAspectId, TableId};

use worth_schema::InvariantReads;

/// Chooses the scope a changed row reaches, from its key alone.
pub(crate) type ScopePrepare =
    Arc<dyn Fn(ChangedRow) -> Result<InvariantScope, InvariantRefusal> + Send + Sync>;

/// Decides one scope over the rows it holds, in id order.
pub(crate) type ScopeCheck = Arc<
    dyn Fn(
            InvariantScope,
            &[ScopedRow],
            Option<super::GateReads<'_>>,
        ) -> Result<(), InvariantRefusal>
        + Send
        + Sync,
>;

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
        check: impl Fn(
                InvariantScope,
                &[ScopedRow],
                Option<super::GateReads<'_>>,
            ) -> Result<(), InvariantRefusal>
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

    pub(super) fn dependencies(&self) -> InvariantReads<'_> {
        InvariantReads {
            table: self.table,
            reads: &self.reads,
            owner: self.owner,
            follows: &self.follows,
            changes: match &self.input {
                InvariantInput::Changes { inputs, .. } => Some(inputs),
                InvariantInput::Rows { .. } | InvariantInput::Nonnegative(_) => None,
            },
        }
    }
}
