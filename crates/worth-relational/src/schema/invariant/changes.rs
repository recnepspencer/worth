//! The declared inputs and per-candidate evidence of a changed-row rule.

use crate::schema::ChangeInputs;
use std::cell::RefCell;
use std::sync::Arc;

use worth_id::EntityId;

use super::{Attempt, InvariantDecl, InvariantInput, InvariantRefusal, ScopedRow};
use crate::rows::Draft;
use crate::Error;

pub(crate) type ChangeCheck =
    Arc<dyn Fn(&InvariantChanges<'_>) -> Result<(), InvariantRefusal> + Send + Sync>;

type Images = (Option<ScopedRow>, Option<ScopedRow>);

/// Only the rule's own deltas, with tracked point and adjacency reads.
/// Reconciliation presents the standing rows and edges as insertions.
pub struct InvariantChanges<'a> {
    pub(crate) inputs: &'a ChangeInputs,
    pub(crate) draft: RefCell<&'a mut Draft>,
    pub(crate) attempt: Attempt<'a>,
    pub(crate) rows: Vec<Images>,
    pub(crate) links: Vec<(u32, EntityId, EntityId, bool)>,
}

impl InvariantChanges<'_> {
    /// Charges `units` of work to the commit or preview deciding this
    /// candidate. A refusal ends the decision with that stop, whatever the
    /// rule answers. Zero units only ask whether it was stopped.
    pub fn charge(&self, units: u64) -> Result<(), Error> {
        self.attempt.charge(units)
    }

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
