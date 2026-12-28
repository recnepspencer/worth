//! Which earlier readers of a region a differing row has moved in or out of.
//! The earlier graph's own regions are asked once per row that moves, and
//! again when that row is written, never once per reader.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::EntityId;
use worth_ptree::{Count, HeapNodeStore, PTree, RegionLaw};
use worth_signal::NodeId;

use super::Rehearsed;
use crate::derived::fault::signal;
use crate::regions::{RowCrossing, RowRegions};
use crate::rows::{RowKey, RowSpace};
use crate::Error;

type Tree<K, V> = PTree<K, V, Count, HeapNodeStore>;

#[derive(Clone)]
pub(super) struct Moved {
    /// How each row an index posts moved, as last compared.
    rows: Tree<EntityId, Arc<[RowCrossing]>>,
    /// How many of those moves reach each earlier reader.
    readers: Tree<NodeId, usize>,
    /// The differing positions that children inherit. No row of a child says
    /// it moved, so while there is one no reader of a region is answered for.
    inherited: Tree<RowKey, ()>,
    /// Rows were written since the last comparison.
    stale: bool,
}

impl Moved {
    pub(super) fn new(
        prior: &Rehearsed,
        differing: &Tree<RowKey, ()>,
        now: &RowSpace,
    ) -> Result<Self, Error> {
        let mut moved = Self::nothing();
        let mut keys = BTreeSet::new();
        let Ok(_) = differing.visit(
            ..,
            |_| true,
            |key, ()| {
                keys.insert(*key);
            },
        );
        moved.follow(prior, (differing, &keys), now)?;
        Ok(moved)
    }

    fn nothing() -> Self {
        Self {
            rows: PTree::new(HeapNodeStore::new()),
            readers: PTree::new(HeapNodeStore::new()),
            inherited: PTree::new(HeapNodeStore::new()),
            stale: false,
        }
    }

    /// Whether the answer of `reader` may rest on a row that has moved.
    pub(super) fn reached(&self, reader: NodeId) -> bool {
        self.stale || matches!(self.readers.get(&reader), Ok(Some(_)))
    }

    /// Compares the rows of `written` again.
    pub(super) fn follow(
        &mut self,
        prior: &Rehearsed,
        (differing, written): (&Tree<RowKey, ()>, &BTreeSet<RowKey>),
        now: &RowSpace,
    ) -> Result<(), Error> {
        let schema = &prior.state.schema;
        if !schema.staged_indexes() {
            return Ok(());
        }
        for key in written {
            if schema.moves_inherited_rank(key.aspect()) {
                let Ok(inherited) = match differing.get(key) {
                    Ok(Some(_)) => self.inherited.insert(*key, ()),
                    Ok(None) => self.inherited.remove(key),
                };
                self.inherited = inherited;
            }
        }
        if !self.inherited.is_empty() {
            self.stale = true;
            return Ok(());
        }
        let mut rows: BTreeSet<_> = written.iter().map(RowKey::entity).collect();
        if self.stale {
            // Children of the settled positions may lie elsewhere now.
            *self = Self::nothing();
            let Ok(_) = differing.visit(
                ..,
                |_| true,
                |key, ()| {
                    rows.insert(key.entity());
                },
            );
        }
        for row in rows {
            self.compare(prior, row, now)?;
        }
        Ok(())
    }

    fn compare(&mut self, prior: &Rehearsed, row: EntityId, now: &RowSpace) -> Result<(), Error> {
        let schema = &prior.state.schema;
        let moves = crate::indexes::crossings(schema, (&prior.rows, now), &[], &[row])?;
        let Ok(before) = self.rows.get(&row);
        let before = before.map(|moves| Arc::clone(&moves));
        if let Some(before) = before {
            self.tally(prior, &before, |count| count.saturating_sub(1))?;
        }
        self.tally(prior, &moves, |count| count.saturating_add(1))?;
        let Ok(rows) = if moves.is_empty() {
            self.rows.remove(&row)
        } else {
            self.rows.insert(row, moves.into())
        };
        self.rows = rows;
        Ok(())
    }

    /// Counts again every reader of a region one of `moves` crosses.
    fn tally(
        &mut self,
        prior: &Rehearsed,
        moves: &[RowCrossing],
        count: impl Fn(usize) -> usize,
    ) -> Result<(), Error> {
        for change in moves {
            let mut crossed = Vec::new();
            let images = || change.before.iter().chain(&change.after);
            (prior.state.graph)
                .visit_regions(
                    prior.state.source,
                    |cover| images().any(|image| RowRegions::may_enter(image, cover)),
                    |reader, region| {
                        if change.crosses(region) {
                            crossed.push(reader);
                        }
                    },
                )
                .map_err(signal)?;
            for reader in crossed {
                let Ok(held) = self.readers.get(&reader);
                let Ok(readers) = match count(held.map_or(0, |held| *held)) {
                    0 => self.readers.remove(&reader),
                    left => self.readers.insert(reader, left),
                };
                self.readers = readers;
            }
        }
        Ok(())
    }
}
