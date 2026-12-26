//! Reversible history and validation of a rebase on another head.
use super::heads::BranchDerived;
use super::DerivedDelta;
use crate::pages::Spilled;
use crate::rows::{CommitWrite, LoggedWrite};
use std::collections::BTreeSet;

use super::advance::advance_marking;
use super::state::{DerivedState, Target};
use crate::rows::{RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// Whether a commit that settled `settled` on another head leaves no
/// target of `state` (a head with rows `head`) to settle when its
/// `changes` land at branch clock `clock`. A head whose graph still waits
/// on unsettled nodes holds none: their recorded reads are stale, so
/// marking cannot find every target the commit's writes reach.
pub(crate) fn rebase_holds(
    state: DerivedState,
    schema: &Schema,
    head: &RowSpace,
    (changes, clock): (&[RowChange], u64),
    settled: &BTreeSet<Target>,
) -> Result<bool, Error> {
    if state.has_unsettled() {
        return Ok(false);
    }
    let (_, marked) = advance_marking(state, schema, head, changes, clock, &|_, _| Ok(true))?;
    Ok(marked.is_subset(settled))
}

impl DerivedDelta {
    pub(crate) fn retain(
        &self,
        before: &RowSpace,
        writes: &[LoggedWrite],
    ) -> Result<Option<Spilled<Self>>, Error> {
        if !self.has_changes() {
            return Ok(None);
        }
        // A pure insertion's inverse is the directory deletion itself.
        // Capture its forward records when undo first creates a redo tip.
        let mut births = BTreeSet::new();
        for w in writes
            .iter()
            .filter(|w| super::advance::is_directory(&w.key) && w.after.is_some())
        {
            if before.get(&w.key)?.is_none() {
                births.insert(w.key.entity());
            }
        }
        Ok((!self
            .changes
            .iter()
            .all(|(target, (old, _))| old.is_none() && births.contains(&target.1)))
        .then(|| Spilled::new(self.clone())))
    }
    pub(crate) fn reverse_birth(
        derived: &BranchDerived,
        schema: &Schema,
        (parent, rows): (&RowSpace, &RowSpace),
        writes: &[CommitWrite],
    ) -> Result<Self, Error> {
        let mut targets = Vec::new();
        for write in writes
            .iter()
            .filter(|w| super::advance::is_directory(&w.key) && w.present)
        {
            if parent.get(&write.key)?.is_none() {
                let mut roots = Vec::new();
                super::advance::declare_for(schema, write.key.entity(), &mut roots)?;
                for root in roots {
                    targets.push(root);
                    let range = Target::children_range(root.0, root.1);
                    derived.tree.visit(
                        range,
                        |_| true,
                        |child, _| {
                            targets.push(*child);
                        },
                    )?;
                }
            }
        }
        targets.sort_unstable();
        let mut changes = Vec::new();
        for t in targets {
            if let Some(record) = derived.record(schema, rows, t)? {
                changes.push((t, (None, Some(record))));
            }
        }
        Ok(Self::new(changes))
    }
}
