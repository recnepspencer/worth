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
use crate::rows::{
    ClusterSpec, DisclosureInput, LoggedWrite, MergeReviewRow, RowChange, SystemCluster,
};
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
        rewind: None,
        changes: Vec::new(),
        footprint: Vec::new(),
    };
    match delta {
        RootDelta::Commit(commit, source) => {
            stage_commit(base, schema, (commit, *source), sealed, &mut staged)?
        }
        RootDelta::Move {
            branch,
            movement,
            home,
            effects,
        } => {
            let reference = *base.reference(*branch)?;
            let before = base.head(*branch)?.snapshot.rows.clone();
            let mut writes = home.clone();
            let mut moved = match *movement {
                Move::Undo { to } => transition(&reference, Movement::Undo { to })?,
                Move::Redo { to } => transition(&reference, Movement::Redo { to })?,
                Move::FastForward {
                    source,
                    to,
                    reconciled,
                } => {
                    retire_reviews(base, (*branch, source), &mut writes)?;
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
                staged.rewind = Some(*branch);
                moved.reconciled = after.reconciled;
            }
            staged.steps.push(Step::Home {
                writes,
                effects: effects.clone(),
                origin: (*branch, moved.clock),
            });
            staged.steps.push(Step::Ref(*branch, Some(moved)));
            staged.changes = before.move_changes(&after.snapshot.rows)?;
            if moved.head != reference.head {
                let mut scratch = base.derived.scratch(*branch);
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
            // Graph reads observe stamps even when a value changed back.
            // Only publish the rows whose fields actually differ.
            staged
                .changes
                .retain(|row| row.before.as_ref().map(|row| row.cell()) != row.after.as_ref());
            if let Move::FastForward { source, .. } = movement
                && *source != MAIN
            {
                super::stages::check_preview_changes(*branch, &staged.changes, None)?;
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
            live,
            ceiling,
            home,
        } => {
            if branch.get() != base.next_branch || *live || branch.get() == u64::MAX {
                return Err(Error::Corrupt("invalid fork identity or class"));
            }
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
                    execution: crate::git::Execution::checked(*branch, *live)?,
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
            staged.steps.push(Step::Fork(*from, *branch, *ceiling));
            if let Some(entry) = base.derived.entry(*from) {
                staged
                    .steps
                    .push(Step::Derived(*branch, Some(entry.clone())));
            }
        }
        RootDelta::Delete { branch, home } => {
            let gone = *base.reference(*branch)?;
            retire_branch(&mut staged, *branch);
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
        RootDelta::Incarnation {
            number, bootstrap, ..
        } => {
            if let Some(owner) = bootstrap {
                if base.incarnation.get() != 0 || *number != 1 {
                    return Err(Error::Corrupt("owner enrollment outside genesis"));
                }
                staged.steps.push(Step::Home {
                    writes: owner.writes(),
                    effects: Vec::new(),
                    origin: (MAIN, 0),
                });
            }
            // A sync on another branch or a checkpoint may have persisted
            // a gesture. Retire it only after replay: a later WAL record
            // could still adopt it. No branch is published to callers yet.
            for reference in base.branches.values() {
                if reference.gesture_of.is_some() {
                    retire_branch(&mut staged, reference.id);
                } else if reference.gesture.is_some() {
                    let mut parent = *reference;
                    parent.gesture = None;
                    staged.steps.push(Step::Ref(parent.id, Some(parent)));
                }
            }
            staged
                .steps
                .push(Step::Incarnation(HomeIncarnation::new(*number)));
        }
    }
    Ok(staged)
}

fn retire_branch(staged: &mut Staged, branch: BranchId) {
    staged.steps.push(Step::DropPlane(branch));
    staged.steps.push(Step::Ref(branch, None));
    staged.steps.push(Step::Derived(branch, None));
}

/// Resolve the pair against the publication root, outside the hashed
/// commit and its read set. A racing Home write restages the delta on
/// the newest root. Replay sees that same range at this log position.
fn retire_reviews(
    base: &DbRoot,
    pair: (BranchId, BranchId),
    writes: &mut Vec<LoggedWrite>,
) -> Result<(), Error> {
    base.home_rows
        .scan(&MergeReviewRow::base(pair).items_range(), |key, _| {
            writes.push(LoggedWrite::authored(*key, None));
        })
}

fn stage_commit(
    base: &DbRoot,
    schema: &Schema,
    (commit, source): (&CommitRecord, Option<BranchId>),
    sealed: Option<Snapshot>,
    staged: &mut Staged,
) -> Result<(), Error> {
    let reference = *base.reference(commit.branch)?;
    if !reference.is_live()
        && commit
            .home
            .iter()
            .any(|w| !super::tx_home::local_write(w.key, commit.branch))
    {
        return Err(Error::EffectPosture {
            branch: commit.branch,
        });
    }
    let clock = base.next_clock(&reference, commit.merge_source())?;
    let head = base.graph.get(reference.head)?;
    let mut parents = vec![reference.head];
    parents.extend(commit.merge_source());
    let id = commit_id(&parents, clock, encode_column(commit)?.as_bytes());
    let changes = changes_of(&head.snapshot.rows, &commit.writes)?;
    if !reference.is_live() || source.is_some() {
        super::stages::check_transfer(base, commit, source, &changes)?;
    }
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
        let mut scratch = base.derived.scratch(commit.branch);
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
    let mut writes = commit.home.clone();
    if let Some(source) = source {
        retire_reviews(base, (commit.branch, source), &mut writes)?;
    }
    staged.steps.push(Step::Home {
        writes,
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
        retire_branch(staged, gesture);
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

/// The branches `footprint` names, ascending and once each.
pub(crate) fn lanes_of(footprint: &[BranchId]) -> Vec<BranchId> {
    let lanes: BTreeSet<BranchId> = footprint.iter().copied().collect();
    lanes.into_iter().collect()
}
