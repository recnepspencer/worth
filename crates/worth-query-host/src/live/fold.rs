//! A live query's fold: count, sum, minimum and maximum of one integer
//! field over every row the query admits (not only its first page), kept
//! current incrementally. An evaluation reads only the rows the branch
//! changed since the last one, as the principal's view discloses them, and
//! re-reduces one path of a [`ReductionTree`] per changed row,
//! `O(log N)`, on its branch or across an undo, a redo or a move of its
//! session to another branch; a change of the principal's authority
//! rebuilds it, so a revoked row or field leaves the answer at once; under
//! a policy that inherits or withholds through relation edges, every
//! commit does. A row whose field is withheld contributes nothing.

use worth_authz::DisclosedField;
use worth_exec::{CancellationSource, ExecutionBudget, ReductionTree, Work};
use worth_id::EntityId;
use worth_value::Value;

use super::reduce::{Aggregate, Partial, Row};
use crate::disclose::{Pinned, Slots};
use crate::home::{discloses_alike, DisclosureFingerprint, Mark};
use crate::query::Matcher;
use crate::session::changes_between;
use crate::{Error, Unknown};

/// How many changed rows an evaluation applies one by one before
/// rebuilding.
const REBUILD_PAST: usize = 4096;

/// The reduction of one integer field over the rows a live query admits.
pub(super) struct FoldTree {
    field: usize,
    tree: ReductionTree<Row, i64, Partial>,
    at: Option<Mark>,
    work: u64,
}

impl FoldTree {
    pub(super) fn of(field: usize) -> Self {
        Self {
            field,
            tree: ReductionTree::new(),
            at: None,
            work: 0,
        }
    }

    /// The work units the last evaluation spent folding: one per tree node
    /// it re-reduced, so one over `k` changed rows of `N` spends
    /// `O(k log N)`.
    pub(super) fn work(&self) -> u64 {
        self.work
    }

    /// The rows of the query's entity changed since `at`, on its branch or
    /// the one the live query followed its session to; `None` when too
    /// many changed, or `at` can no longer be read under the posture it was
    /// folded under, or other authority decides the branch it is on now,
    /// so the fold rebuilds.
    fn changes(
        pinned: &Pinned,
        matcher: &Matcher<'_>,
        at: Mark,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        let table = matcher.layout.table;
        let reopened = pinned.core.reopen(at, pinned.reader)?;
        let view = pinned.view()?;
        let Some(from) = reopened.filter(|from| from.posture == at.posture) else {
            return Ok(None);
        };
        if !discloses_alike(&from.view, &view)? {
            return Ok(None);
        }
        let between = changes_between(&pinned.core, &view, &from.view, REBUILD_PAST);
        let changes = Unknown::Commit.absent(between)?;
        Ok(changes.flatten().map(|changes| {
            (changes.into_iter())
                .map(|change| change.entity)
                .filter(|entity| entity.table() == table)
                .collect()
        }))
    }

    fn apply(
        &mut self,
        (work, pinned): (&Work, &Pinned),
        matcher: &Matcher<'_>,
        changed: &[EntityId],
    ) -> Result<(), Error> {
        for entity in changed {
            let value = (matcher.row(pinned, *entity)?).and_then(|slots| self.value_in(&slots));
            match value {
                Some(value) => self.tree.insert(work, Row(*entity), value)?,
                None => self.tree.remove(work, &Row(*entity))?,
            };
        }
        Ok(())
    }

    fn rebuild(
        &mut self,
        (work, pinned): (&Work, &Pinned),
        matcher: &Matcher<'_>,
    ) -> Result<(), Error> {
        let (rows, _) = matcher.candidates(pinned)?;
        let mut entries = Vec::new();
        for (row, slots) in rows {
            if !matcher.admits(&row, &slots)? {
                continue;
            }
            if let Some(value) = self.value_in(&slots) {
                entries.push((Row(row.row().entity()), value));
            }
        }
        self.tree = ReductionTree::build(work, entries)?;
        Ok(())
    }

    /// The field's value in `slots`, when the reader observes it.
    fn value_in(&self, slots: &Slots) -> Option<i64> {
        match slots.get(self.field) {
            Some(Some(DisclosedField::Value(Value::Int(value)))) => Some(*value),
            _ => None,
        }
    }
}

impl FoldTree {
    /// Brings the fold to the commit `pinned` shows under `posture` and
    /// answers the reduction then. The posture names the relation epoch
    /// when the policy reads relation edges, which row changes never name,
    /// so moving an edge rebuilds.
    pub(super) fn update(
        &mut self,
        pinned: &Pinned,
        matcher: &Matcher<'_>,
        posture: DisclosureFingerprint,
    ) -> Result<Aggregate, Error> {
        let work = Work::new(
            pinned.core.config.workers,
            ExecutionBudget::new(None, None),
            CancellationSource::new().token(),
        );
        let now = Mark {
            branch: pinned.branch(),
            commit: pinned.commit(),
            posture,
        };
        match self.at {
            Some(at) if at == now => {}
            Some(at) => match Self::changes(pinned, matcher, at)? {
                Some(changed) => self.apply((&work, pinned), matcher, &changed)?,
                None => self.rebuild((&work, pinned), matcher)?,
            },
            None => self.rebuild((&work, pinned), matcher)?,
        }
        self.at = Some(now);
        self.work = work.ledger().work_units();
        Ok(Partial::answer(self.tree.value()))
    }

    /// Forgets where the fold stands, so the next update rebuilds: an
    /// evaluation the posture moved under may have read some rows under
    /// another posture than the one it recorded.
    pub(super) fn invalidate(&mut self) {
        self.at = None;
    }
}
