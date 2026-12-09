//! Applying one root delta to a root. The writer fence and recovery replay
//! both come through here, so what is published live is exactly what a
//! reopen rebuilds.

use worth_id::{BranchId, CommitId, HomeIncarnation, Stamp};

use super::feed::feed_indexes;
use super::record::{Advance, CommitRecord, Move, RootDelta};
use super::root::{DbRoot, MAIN};
use crate::effects::{effect_key, EffectIntent, EffectRecord, EffectState};
use crate::git::{commit_id, transition, BranchRef, CommitNode, Movement, Snapshot};
use crate::pages::Spilled;
use crate::rows::{branch_stamp, LoggedWrite, RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;
use worth_value::encode_column;

/// Where a delta sits in the WAL: home rows it writes take its stamp, and
/// effects it enqueues take ids from its LSN.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogPosition {
    pub(crate) lsn: u64,
    pub(crate) stamp: Stamp,
}

/// A root after one delta, and what the delta changed.
pub(crate) struct Applied {
    pub(crate) root: DbRoot,
    pub(crate) commit: Option<CommitId>,
    pub(crate) branch: Option<BranchId>,
    pub(crate) changes: Vec<RowChange>,
    pub(crate) effects: Vec<u64>,
}

/// The changes `writes` make to `rows`, each with the version it replaces.
pub(crate) fn changes_of(rows: &RowSpace, writes: &[LoggedWrite]) -> Result<Vec<RowChange>, Error> {
    writes
        .iter()
        .map(|write| {
            Ok(RowChange {
                key: write.key,
                before: rows.get(&write.key)?,
                after: write.after.clone(),
            })
        })
        .collect()
}

pub(crate) fn apply(
    root: &DbRoot,
    schema: &Schema,
    delta: &RootDelta,
    at: LogPosition,
    sealed: Option<Snapshot>,
) -> Result<Applied, Error> {
    let mut next = root.clone();
    let mut applied = Applied {
        root: DbRoot::empty_like(root),
        commit: None,
        branch: None,
        changes: Vec::new(),
        effects: Vec::new(),
    };
    match delta {
        RootDelta::Commit(commit) => {
            let (id, changes, effects) = apply_commit(&mut next, schema, commit, at, sealed)?;
            applied.commit = Some(id);
            applied.branch = Some(commit.branch);
            applied.changes = changes;
            applied.effects = effects;
        }
        RootDelta::Move {
            branch,
            movement,
            home,
            effects,
        } => {
            let reference = *next.reference(*branch)?;
            let before = next.head(*branch)?.snapshot.rows.clone();
            let moved = match *movement {
                Move::Undo { to } => transition(&reference, Movement::Undo { to })?,
                Move::Redo { to } => transition(&reference, Movement::Redo { to })?,
                Move::FastForward { to } => {
                    let clock = reference.clock.max(next.commit(to)?.clock);
                    // A fast-forward replaces rows without a commit of this
                    // branch, so it counts as a rewind for read validation.
                    let mut moved = transition(&reference, Movement::Merge { head: to, clock })?;
                    moved.rewinds += 1;
                    moved
                }
                Move::Share(sharing) => transition(&reference, Movement::SetSharing(sharing))?,
            };
            applied.effects = apply_home(&mut next, home, effects, (*branch, moved.clock), at)?;
            next.branches.insert(*branch, moved);
            let after = next.head(*branch)?;
            applied.changes = diff_rows(
                &before,
                &after.snapshot.rows,
                &next,
                reference.head,
                moved.head,
            )?;
            applied.branch = Some(*branch);
            applied.commit = Some(moved.head);
        }
        RootDelta::Fork {
            branch,
            from,
            durability,
            gesture_of,
        } => {
            let source = *next.reference(*from)?;
            next.branches.insert(
                *branch,
                BranchRef {
                    id: *branch,
                    incarnation: next.incarnation,
                    movement_generation: 0,
                    head: source.head,
                    sharing: crate::git::Sharing::Private,
                    durability: *durability,
                    redo_tip: None,
                    undo_group: 0,
                    clock: source.clock,
                    rewinds: 0,
                    gesture: None,
                    gesture_of: *gesture_of,
                },
            );
            if let Some(parent) = gesture_of {
                next.branches
                    .get_mut(parent)
                    .ok_or(Error::UnknownBranch(*parent))?
                    .gesture = Some(*branch);
            }
            next.next_branch = next.next_branch.max(branch.get() + 1);
        }
        RootDelta::Delete { branch } => {
            let gone = next
                .branches
                .remove(branch)
                .ok_or(Error::UnknownBranch(*branch))?;
            if let Some(parent) = gone
                .gesture_of
                .and_then(|parent| next.branches.get_mut(&parent))
            {
                parent.gesture = None;
            }
        }
        RootDelta::Home { writes, effects } => {
            applied.effects = apply_home(&mut next, writes, effects, (MAIN, 0), at)?;
        }
        RootDelta::Incarnation(incarnation) => {
            next.incarnation = HomeIncarnation::new(*incarnation)
        }
    }
    applied.root = next;
    Ok(applied)
}

fn apply_commit(
    root: &mut DbRoot,
    schema: &Schema,
    commit: &CommitRecord,
    at: LogPosition,
    sealed: Option<Snapshot>,
) -> Result<(CommitId, Vec<RowChange>, Vec<u64>), Error> {
    let reference = *root.reference(commit.branch)?;
    let clock = reference.clock + 1;
    let head = root.graph.get(reference.head)?;
    let mut parents = vec![reference.head];
    parents.extend(commit.merge_source);
    let id = commit_id(&parents, clock, encode_column(commit)?.as_bytes());
    let changes = changes_of(&head.snapshot.rows, &commit.writes)?;
    let snapshot = match sealed {
        Some(snapshot) => snapshot,
        None => {
            let mut rows = head.snapshot.rows.clone();
            rows.apply(&changes, branch_stamp(clock))?;
            let indexes = feed_indexes(
                schema,
                head.snapshot.indexes.clone(),
                (&head.snapshot.rows, &rows),
                &changes,
            )?;
            Snapshot { rows, indexes }
        }
    };
    let effects = apply_home(
        root,
        &commit.home,
        &commit.effects,
        (commit.branch, clock),
        at,
    )?;
    let generation = root.graph.generation_after(&parents)?;
    let ordinal = root.graph.next_ordinal();
    root.graph.insert(CommitNode {
        id,
        ordinal,
        parents,
        generation,
        branch: commit.branch,
        clock,
        kind: commit.kind,
        undo_group: commit.undo_group,
        writes: Spilled::new(commit.writes.clone()),
        effects: effects.clone(),
        snapshot,
    })?;
    let movement = match commit.advance {
        Advance::UserCommit => Movement::UserCommit { head: id, clock },
        Advance::Merge => Movement::Merge { head: id, clock },
        Advance::GestureAdopt => Movement::GestureAdopt { head: id, clock },
    };
    let mut moved = transition(&reference, movement)?;
    moved.undo_group = commit.undo_group;
    if commit.advance == Advance::GestureAdopt
        && let Some(gesture) = moved.gesture.take()
    {
        root.branches.remove(&gesture);
    }
    root.branches.insert(commit.branch, moved);
    Ok((id, changes, effects))
}

/// Writes home rows and enqueues effects, stamped with the delta's position.
fn apply_home(
    root: &mut DbRoot,
    writes: &[LoggedWrite],
    effects: &[EffectIntent],
    origin: (BranchId, u64),
    at: LogPosition,
) -> Result<Vec<u64>, Error> {
    let mut changes = changes_of(&root.home_rows, writes)?;
    let ids: Vec<u64> = (0..effects.len() as u64)
        .map(|ordinal| (at.lsn << 16) | ordinal)
        .collect();
    for (id, intent) in ids.iter().zip(effects) {
        let record = EffectRecord {
            id: *id,
            intent: intent.clone(),
            origin: origin.0,
            origin_clock: origin.1,
            state: EffectState::Pending,
            claims: 0,
            dispatchable: true,
        };
        changes.push(RowChange {
            key: effect_key(*id),
            before: None,
            after: Some(record.cell()),
        });
    }
    changes.sort_by_key(|change| change.key);
    root.home_rows.apply(&changes, at.stamp)?;
    Ok(ids)
}

/// The branch rows that differ between two heads, found from the writes of
/// the commits between them.
fn diff_rows(
    before: &RowSpace,
    after: &RowSpace,
    root: &DbRoot,
    from: CommitId,
    to: CommitId,
) -> Result<Vec<RowChange>, Error> {
    let mut keys = std::collections::BTreeSet::new();
    for (head, below) in [(from, to), (to, from)] {
        for node in root.graph.exclusive(head, below)? {
            keys.extend(node.writes.load()?.iter().map(|write| write.key));
        }
    }
    let mut changes = Vec::new();
    for key in keys {
        let (old, new) = (before.get(&key)?, after.get(&key)?);
        if old.as_ref().map(|row| row.cell()) != new.as_ref().map(|row| row.cell()) {
            changes.push(RowChange {
                key,
                before: old,
                after: new.map(|row| row.cell().clone()),
            });
        }
    }
    Ok(changes)
}
