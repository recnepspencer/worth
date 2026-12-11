//! A live query's fold: count, sum, minimum and maximum of one integer
//! field over every row the query admits (not only its first page), kept
//! in a [`ReductionTree`] by the rows the live query keeps admitted: one
//! path re-reduced per changed row, `O(log N)`, or the tree rebuilt with
//! theirs. A row whose field is withheld contributes nothing.

use worth_authz::DisclosedField;
use worth_exec::{ReductionTree, Work};
use worth_id::EntityId;
use worth_value::Value;

use super::reduce::{Aggregate, Partial, Row};
use crate::disclose::Slots;
use crate::Error;

/// The reduction of one integer field over the rows a live query admits.
pub(super) struct FoldTree {
    field: usize,
    tree: ReductionTree<Row, i64, Partial>,
    work: u64,
}

impl FoldTree {
    pub(super) fn of(field: usize) -> Self {
        Self {
            field,
            tree: ReductionTree::new(),
            work: 0,
        }
    }

    /// The folded field.
    pub(super) fn field(&self) -> usize {
        self.field
    }

    /// The work units the last evaluation spent folding: one per tree node
    /// it re-reduced, so one over `k` changed rows of `N` spends
    /// `O(k log N)`.
    pub(super) fn work(&self) -> u64 {
        self.work
    }

    pub(super) fn answer(&self) -> Aggregate {
        Partial::answer(self.tree.value())
    }

    /// Row `entity` as now admitted with `slots`, or no longer admitted.
    pub(super) fn set(
        &mut self,
        work: &Work,
        entity: EntityId,
        slots: Option<&Slots>,
    ) -> Result<(), Error> {
        match slots.and_then(|slots| self.value_in(slots)) {
            Some(value) => self.tree.insert(work, Row(entity), value)?,
            None => self.tree.remove(work, &Row(entity))?,
        };
        Ok(())
    }

    /// The fold of exactly `rows`, rebuilt.
    pub(super) fn rebuild<'s>(
        &mut self,
        work: &Work,
        rows: impl Iterator<Item = (EntityId, &'s Slots)>,
    ) -> Result<(), Error> {
        let entries = rows
            .filter_map(|(entity, slots)| Some((Row(entity), self.value_in(slots)?)))
            .collect();
        self.tree = ReductionTree::build(work, entries)?;
        Ok(())
    }

    /// Records what `work` spent as the last evaluation's.
    pub(super) fn charged(&mut self, work: &Work) {
        self.work = work.ledger().work_units();
    }

    /// The field's value in `slots`, when the reader observes it.
    fn value_in(&self, slots: &Slots) -> Option<i64> {
        match slots.get(self.field) {
            Some(Some(DisclosedField::Value(Value::Int(value)))) => Some(*value),
            _ => None,
        }
    }
}
