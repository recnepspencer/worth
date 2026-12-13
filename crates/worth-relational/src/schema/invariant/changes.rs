//! The declared inputs and per-candidate evidence of a changed-row rule.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::{InvariantDecl, InvariantInput, InvariantRefusal, ScopedRow};
use crate::rows::Draft;
use crate::Error;

/// Each table supplies its aspect order. Only watches trigger a check.
/// A relation supplies the expected source and target tables.
// v2-guard: plain-data
#[derive(Clone, Default)]
pub struct ChangeInputs {
    pub watched: BTreeMap<TableId, Vec<SchemaAspectId>>,
    pub reads: BTreeMap<TableId, Vec<SchemaAspectId>>,
    pub links: BTreeMap<u32, (TableId, TableId)>,
}

pub(crate) type ChangeCheck =
    Arc<dyn Fn(&InvariantChanges<'_>) -> Result<(), InvariantRefusal> + Send + Sync>;

type Images = (Option<ScopedRow>, Option<ScopedRow>);

/// Only the rule's own deltas, with tracked point and adjacency reads.
/// Reconciliation presents the standing rows and edges as insertions.
pub struct InvariantChanges<'a> {
    pub(crate) inputs: &'a ChangeInputs,
    pub(crate) draft: RefCell<&'a mut Draft>,
    pub(crate) failure: Cell<Option<Error>>,
    pub(crate) rows: Vec<Images>,
    pub(crate) links: Vec<(u32, EntityId, EntityId, bool)>,
}

impl InvariantChanges<'_> {
    /// Before and after, sorted by entity id.
    pub fn rows(&self) -> &[Images] {
        &self.rows
    }

    /// Relation kind, source, target and whether added, in key order.
    pub fn links(&self) -> &[(u32, EntityId, EntityId, bool)] {
        &self.links
    }
}

impl InvariantDecl {
    /// One decision over all net edits to the declared tables and edges.
    pub fn changes(
        name: &'static str,
        inputs: ChangeInputs,
        check: impl Fn(&InvariantChanges<'_>) -> Result<(), InvariantRefusal> + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let table = inputs
            .watched
            .keys()
            .next()
            .copied()
            .or_else(|| inputs.links.values().next().map(|pair| pair.0))
            .ok_or(Error::Schema("a changed-row rule needs a watch"))?;
        Ok(Self {
            name,
            table,
            reads: Vec::new(),
            owner: None,
            follows: Vec::new(),
            input: InvariantInput::Changes {
                inputs,
                check: Arc::new(check),
            },
        })
    }
}
