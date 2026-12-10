//! Staging a root delta against the branch state it moves: the new head
//! with its rows, indexes and derived graph, and every reference the delta
//! moves, read from `base`. Only branch state the delta's lanes hold is
//! read, so a delta staged on one root splices onto any later root that
//! still holds that state (see [`super::splice`]).

use std::collections::BTreeSet;

use worth_id::{BranchId, CommitId, HomeIncarnation, SchemaAspectId};

use super::apply::changes_of;
use super::feed::feed_indexes;
use super::record::{Advance, CommitRecord, Move, RootDelta};
use super::root::{DbRoot, MAIN};
use super::splice::{Node, Staged, StagedNode, Step};
use crate::git::{commit_id, transition, BranchRef, Movement, Snapshot};
use crate::pages::Spilled;
use crate::rows::{ClusterSpec, DisclosureInput, RowChange, RowSpace, SystemCluster, AUTHORED};
use crate::schema::Schema;
use crate::Error;
use worth_value::encode_column;

/// Stages `delta` against `base`, with `sealed` as the commit's head when
/// sealing already built it.
pub(crate) fn stage(
    base: &DbRoot,
    schema: &Schema,
    delta: &RootDelta,
    sealed: Option<Snapshot>,
) -> Result<Staged, Error> {
    let mut staged = Staged {
        steps: Vec::new(),
        commit: None,
        branch: None,
        changes: Vec::new(),
        footprint: Vec::new(),
    };
    match delta {
        RootDelta::Commit(commit) => stage_commit(base, schema, commit, sealed, &mut staged)?,
        RootDelta::Move {
            branch,
            movement,
            home,
            effects,
        } => {
            let reference = *base.reference(*branch)?;
            let before = base.head(*branch)?.snapshot.rows.clone();
            let mut moved = match *movement {
                Move::Undo { to } => transition(&reference, Movement::Undo { to })?,
                Move::Redo { to } => transition(&reference, Movement::Redo { to })?,
                Move::FastForward { to, reconciled } => {
                    let clock = reference.clock.max(base.commit(to)?.clock);
                    // A fast-forward replaces rows without a commit of this
                    // branch, so it counts as a rewind for read validation.
                    let mut moved = transition(&reference, Movement::Merge { head: to, clock })?;
                    moved.rewinds += 1;
                    moved.reconciled = reconciled;
                    moved
                }
                Move::Share(sharing) => transition(&reference, Movement::SetSharing(sharing))?,
            };
            let after = base.commit(moved.head)?;
            if matches!(movement, Move::Undo { .. } | Move::Redo { .. }) {
                moved.reconciled = after.reconciled;
            }
            staged.steps.push(Step::Home {
                writes: home.clone(),
                effects: effects.clone(),
                origin: (*branch, moved.clock),
            });
            staged.steps.push(Step::Ref(*branch, Some(moved)));
            staged.changes = diff_rows(
                &before,
                &after.snapshot.rows,
                base,
                reference.head,
                moved.head,
            )?;
            if moved.head != reference.head {
                let mut scratch = base.derived.only(*branch);
                match after.snapshot.derived.as_ref() {
                    Some(kept) => scratch.set(*branch, moved.head, kept.clone()),
                    None if schema.derived().is_empty() => scratch.forget(*branch),
                    None => scratch.rewound(
                        schema,
                        *branch,
                        (reference.head, moved.head),
                        (&before, &after.snapshot.rows),
                        &staged.changes,
                    )?,
                }
                staged
                    .steps
                    .push(Step::Derived(*branch, scratch.entry(*branch).cloned()));
            }
            staged.branch = Some(*branch);
            staged.commit = Some(moved.head);
            staged.footprint = vec![*branch];
        }
        RootDelta::Fork {
            branch,
            from,
            durability,
            gesture_of,
            home,
        } => {
            let source = *base.reference(*from)?;
            staged.steps.push(Step::Home {
                writes: home.clone(),
                effects: Vec::new(),
                origin: (*from, 0),
            });
            staged.steps.push(Step::Ref(
                *branch,
                Some(BranchRef {
                    id: *branch,
                    incarnation: base.incarnation,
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
                    reconciled: source.reconciled,
                }),
            ));
            // The new branch needs no lane: no operation can take one for it
            // before the fork is shown.
            staged.footprint = vec![*from];
            if let Some(parent) = gesture_of {
                let mut opened = *base.reference(*parent)?;
                opened.gesture = Some(*branch);
                staged.steps.push(Step::Ref(*parent, Some(opened)));
                staged.footprint.push(*parent);
            }
            staged.steps.push(Step::NextBranch(branch.get() + 1));
            if let Some(entry) = base.derived.entry(*from) {
                staged
                    .steps
                    .push(Step::Derived(*branch, Some(entry.clone())));
            }
        }
        RootDelta::Delete { branch, home } => {
            let gone = *base.reference(*branch)?;
            staged.steps.push(Step::Ref(*branch, None));
            staged.steps.push(Step::Derived(*branch, None));
            staged.steps.push(Step::DropPlane(*branch));
            staged.steps.push(Step::Home {
                writes: home.clone(),
                effects: Vec::new(),
                origin: (*branch, 0),
            });
            staged.footprint = vec![*branch];
            if let Some(parent) = gone.gesture_of
                && let Some(found) = base.branches.get(&parent)
            {
                let mut closed = *found;
                closed.gesture = None;
                staged.steps.push(Step::Ref(parent, Some(closed)));
                staged.footprint.push(parent);
            }
        }
        RootDelta::Home { writes, effects } => staged.steps.push(Step::Home {
            writes: writes.clone(),
            effects: effects.clone(),
            origin: (MAIN, 0),
        }),
        RootDelta::Incarnation(incarnation) => staged
            .steps
            .push(Step::Incarnation(HomeIncarnation::new(*incarnation))),
    }
    Ok(staged)
}

fn stage_commit(
    base: &DbRoot,
    schema: &Schema,
    commit: &CommitRecord,
    sealed: Option<Snapshot>,
    staged: &mut Staged,
) -> Result<(), Error> {
    let reference = *base.reference(commit.branch)?;
    let clock = reference.clock + 1;
    let head = base.graph.get(reference.head)?;
    let mut parents = vec![reference.head];
    parents.extend(commit.merge_source);
    let id = commit_id(&parents, clock, encode_column(commit)?.as_bytes());
    let changes = changes_of(&head.snapshot.rows, &commit.writes)?;
    let mut snapshot = match sealed {
        Some(snapshot) => snapshot,
        None => {
            let mut rows = head.snapshot.rows.clone();
            rows.apply_phased(&changes, clock)?;
            let indexes = feed_indexes(
                schema,
                head.snapshot.indexes.clone(),
                (&head.snapshot.rows, &rows),
                &changes,
            )?;
            Snapshot {
                rows,
                indexes,
                derived: None,
            }
        }
    };
    if !schema.derived().is_empty() {
        let mut scratch = base.derived.only(commit.branch);
        match &snapshot.derived {
            Some(settled) => scratch.set(commit.branch, id, settled.clone()),
            None => {
                snapshot.derived = scratch.advanced(
                    schema,
                    commit.branch,
                    (reference.head, id),
                    &head.snapshot.rows,
                    (&changes, clock),
                )?
            }
        }
        staged.steps.push(Step::Derived(
            commit.branch,
            scratch.entry(commit.branch).cloned(),
        ));
    }
    staged.steps.push(Step::Home {
        writes: commit.home.clone(),
        effects: commit.effects.clone(),
        origin: (commit.branch, clock),
    });
    staged
        .steps
        .push(Step::Graph(Node::Staged(Box::new(StagedNode {
            id,
            generation: base.graph.generation_after(&parents)?,
            parents,
            branch: commit.branch,
            clock,
            kind: commit.kind,
            undo_group: commit.undo_group,
            writes: Spilled::new(commit.writes.clone()),
            snapshot,
            reconciled: commit.reconciled,
            relation_epoch: relation_epoch(schema, &changes, (id, head.relation_epoch)),
            meta: commit.meta.clone(),
        }))));
    let movement = match commit.advance {
        Advance::UserCommit => Movement::UserCommit { head: id, clock },
        Advance::Merge => Movement::Merge { head: id, clock },
        Advance::GestureAdopt => Movement::GestureAdopt { head: id, clock },
    };
    let mut moved = transition(&reference, movement)?;
    moved.undo_group = commit.undo_group;
    moved.reconciled = commit.reconciled;
    staged.footprint = vec![commit.branch];
    if commit.advance == Advance::GestureAdopt
        && let Some(gesture) = moved.gesture.take()
    {
        staged.steps.push(Step::Ref(gesture, None));
        staged.steps.push(Step::Derived(gesture, None));
        staged.steps.push(Step::DropPlane(gesture));
        staged.footprint.push(gesture);
    }
    staged.steps.push(Step::Ref(commit.branch, Some(moved)));
    staged.changes = changes;
    staged.commit = Some(id);
    staged.branch = Some(commit.branch);
    Ok(())
}

/// The relation epoch of commit `id`, whose rows differ from its mainline
/// parent's by `changes`: itself when it moves a row authorization reads
/// from the branch, else its parent's `epoch`. A placement decides only
/// its own entity's rows, so placing a new entity or deleting one moves no
/// epoch (the entity's edges, which can decide other rows, are rows of
/// their own and move it when they go); moving an existing entity does. A
/// field a path rule's hop predicate compares decides other rows too, so
/// any change to an aspect holding one moves it.
fn relation_epoch(
    schema: &Schema,
    changes: &[RowChange],
    (id, epoch): (CommitId, CommitId),
) -> CommitId {
    let compared = schema.policy().deciding_aspects();
    match changes
        .iter()
        .any(|change| moves_relation(&compared, change))
    {
        true => id,
        false => epoch,
    }
}

/// Whether `change` moves a row authorization reads from the branch: an
/// existing entity's placement, a relation edge, or a field a path rule's
/// hop predicate compares (one of `compared`, ascending).
pub(crate) fn moves_relation(compared: &[SchemaAspectId], change: &RowChange) -> bool {
    let decides = ClusterSpec::of(&change.key)
        .is_ok_and(|spec| spec.disclosure == DisclosureInput::DecidesOnBranch);
    match change.key.cluster() == SystemCluster::Directory.id() {
        true => match (&change.before, &change.after) {
            (Some(before), Some(after)) => decides && before.cell() != after,
            (None, _) | (_, None) => false,
        },
        false => {
            decides
                || (SystemCluster::of(change.key.cluster()).is_none()
                    && compared.binary_search(&change.key.aspect()).is_ok())
        }
    }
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
    let mut keys = BTreeSet::new();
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
                phase: AUTHORED,
            });
        }
    }
    Ok(changes)
}

/// The branches `footprint` names, ascending and once each.
pub(crate) fn lanes_of(footprint: &[BranchId]) -> Vec<BranchId> {
    let lanes: BTreeSet<BranchId> = footprint.iter().copied().collect();
    lanes.into_iter().collect()
}
