//! Changed-row checks consume the same net edits as scoped invariants.
//! Only reconciliation supplies a complete directory and outgoing edges.

use std::cell::{Cell, RefCell};

use worth_id::EntityId;

use super::followed::{read_row, row_image};
use crate::rows::{sources, targets, Draft, Edge};
use crate::schema::{ChangeCheck, ChangeInputs, InvariantChanges, ScopedRow, WalkDirection};
use crate::Error;

pub(super) fn decide(
    (rule, inputs, check): (&'static str, &ChangeInputs, &ChangeCheck),
    draft: &mut Draft,
    entities: impl Iterator<Item = EntityId>,
    edges: impl Iterator<Item = (Edge, bool)>,
    reconcile: bool,
) -> Result<(), Error> {
    // Both the touched set and the standing directory yield each id once.
    let mut rows = Vec::new();
    for entity in entities {
        let Some(fields) = inputs.watched.get(&entity.table()) else {
            continue;
        };
        let before = if reconcile {
            None
        } else {
            row_image(draft, entity, fields, true)?
        };
        let after = read_row(draft, entity, fields)?;
        if before != after {
            rows.push((before, after));
        }
    }
    // Only the outgoing half seeds an edge. Merge additions and removals
    // in endpoint order, independent of the operation sequence.
    let mut links: Vec<_> = edges
        .filter(|(edge, _)| inputs.links.contains_key(&edge.kind))
        .map(|(edge, added)| (edge.kind, edge.from, edge.to, added))
        .collect();
    if rows.is_empty() && links.is_empty() {
        return Ok(());
    }
    links.sort_unstable();
    let changes = InvariantChanges {
        inputs,
        draft: RefCell::new(draft),
        failure: Cell::new(None),
        rows,
        links,
    };
    let result = check(&changes);
    if let Some(error) = changes.failure.take() {
        return Err(error);
    }
    result.map_err(|refusal| Error::RuleViolated {
        rule,
        message: refusal.0,
    })
}

impl InvariantChanges<'_> {
    /// Read the declared fields and placement through the writer's fence.
    pub fn candidate(&self, entity: EntityId) -> Result<Option<ScopedRow>, Error> {
        self.tracked(|draft| {
            let fields = self
                .inputs
                .reads
                .get(&entity.table())
                .ok_or(Error::Schema("undeclared candidate row read"))?;
            read_row(draft, entity, fields)
        })
    }

    /// One tracked adjacency of a watched kind, including an empty range.
    pub fn neighbors(
        &self,
        kind: u32,
        direction: WalkDirection,
        entity: EntityId,
    ) -> Result<Vec<EntityId>, Error> {
        self.tracked(|draft| {
            let &(from, to) = self
                .inputs
                .links
                .get(&kind)
                .ok_or(Error::UnknownRelation(kind))?;
            match direction {
                WalkDirection::Out if entity.table() == from => targets(draft, entity, kind),
                WalkDirection::In if entity.table() == to => sources(draft, entity, kind),
                WalkDirection::Out | WalkDirection::In | WalkDirection::Both => Err(Error::Schema(
                    "expected one direction from a declared endpoint",
                )),
            }
        })
    }

    // Preserve the original storage failure across the callback, even
    // when it handles the error and returns a verdict.
    fn tracked<T>(&self, read: impl FnOnce(&mut Draft) -> Result<T, Error>) -> Result<T, Error> {
        if let Some(error) = self.failure.take() {
            self.failure.set(Some(error.clone()));
            return Err(error);
        }
        read(&mut self.draft.borrow_mut())
            .inspect_err(|error| self.failure.set(Some(error.clone())))
    }
}
