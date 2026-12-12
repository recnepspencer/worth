//! Moving a branch's derived state where no settled state was kept: a
//! commit rebased onto a head that moved, and an undo, redo or
//! fast-forward to a commit whose state a checkpoint let go.
//!
//! A rebased commit settled its outputs on the head it began on. Its
//! outputs still hold on the new head only if every target the new head's
//! graph marks for its writes is one it settled itself: such a target's
//! reads were fenced, so they read the same on both heads. Any other target
//! reads something the other commit changed, and the commit is refused.
//!
//! A move rewinds rows to versions stamped before reads the graph recorded,
//! which a graph commit cannot take: the moved state is a fresh graph over
//! the moved rows, hydrated with every settled node whose reads the move
//! left alone, so the next settlement evaluates only what the move changed.

use std::collections::BTreeSet;

use worth_id::Stamp;

use super::advance::{advance_marking, declare_for, is_directory};
use super::persist::{Read, Settled};
use super::state::{DerivedState, Target};
use crate::rows::{RowChange, RowKey, RowSpace};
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
    let (_, marked) = advance_marking(state, schema, head, changes, clock)?;
    Ok(marked.is_subset(settled))
}

/// Undo must retain the revision covering the nodes' change stamps.
/// Redo and fast-forward can bring newer rows that hydration must admit.
pub(super) fn moved_revision(revision: Stamp, rows: &RowSpace) -> Stamp {
    rows.tree()
        .summary()
        .max_stamp()
        .map_or(revision, |newest| revision.max(newest))
}

/// `state` moved to rows `rows` over `changes`, the rows that differ,
/// without running a producer: every target the move keeps, hydrated with
/// its settled state unless it read a changed row or range, and every
/// target of an entity the move creates, declared to settle.
pub(crate) fn rewound(
    state: DerivedState,
    schema: &Schema,
    rows: &RowSpace,
    changes: &[RowChange],
) -> Result<DerivedState, Error> {
    let changed: BTreeSet<RowKey> = changes.iter().map(|change| change.key).collect();
    let (mut removed, mut declare) = (BTreeSet::new(), Vec::new());
    for change in changes.iter().filter(|change| is_directory(&change.key)) {
        match (&change.before, &change.after) {
            (None, Some(_)) => declare_for(schema, change.key.entity(), &mut declare)?,
            (Some(_), None) => {
                removed.insert(change.key.entity());
            }
            _ => {}
        }
    }
    let mut parts = state.export();
    let gone: Vec<Target> = parts
        .nodes
        .iter()
        .filter(|(target, _)| removed.contains(&target.1))
        .map(|(target, _)| *target)
        .collect();
    parts
        .nodes
        .retain(|(target, _)| !removed.contains(&target.1));
    for (_, settled) in &mut parts.nodes {
        if settled
            .as_ref()
            .is_some_and(|settled| reads_any(settled, &changed))
        {
            *settled = None;
        }
    }
    parts
        .nodes
        .extend(declare.into_iter().map(|target| (target, None)));
    parts.nodes.sort_unstable_by_key(|(target, _)| *target);
    parts.nodes.dedup_by_key(|(target, _)| *target);
    parts.revision = moved_revision(parts.revision, rows);
    let mut moved = DerivedState::hydrated(schema, rows, &parts, state.base())?;
    gone.into_iter().for_each(|target| moved.touch(target));
    Ok(moved)
}

/// Whether `settled` read a row of `changed` or a range holding one.
fn reads_any(settled: &Settled, changed: &BTreeSet<RowKey>) -> bool {
    settled.reads.iter().any(|read| match read {
        Read::Row { key, .. } | Read::Output { row: key, .. } => changed.contains(key),
        Read::Range { low, high, .. } => changed.range(*low..=*high).next().is_some(),
    })
}
