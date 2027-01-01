//! Staging a root delta against the branch state it moves: the new head
//! with its rows, indexes and derived graph, and every reference the delta
//! moves, read from `base`. Only branch state the delta's lanes hold is
//! read, so a delta staged on one root splices onto any later root that
//! still holds that state (see [`super::splice`]).

use worth_id::{BranchId, HomeIncarnation};

use super::apply::changes_of;
use super::feed::feed_indexes;
use super::logged::CommitPayload;
use super::movement::Move;
use super::opened::Opened;
use super::record::{Advance, RefOp, RootDelta};
use super::relation::relation_epoch;
use super::root::{DbRoot, MAIN};
use super::splice::{Node, Staged, StagedNode, Step};
use crate::git::{transition, Movement, Snapshot};
use crate::pages::Spilled;
use crate::schema::Schema;
use crate::Error;

/// Stage for publication. The publisher retains the delta's unflushed
/// cells through the cut and flushes them before making the root visible.
/// In-memory previews use [`super::apply`] to keep private spills resident.
pub fn stage(
    base: &DbRoot,
    schema: &Schema,
    delta: &RootDelta,
    sealed: Option<Snapshot>,
) -> Result<Staged, Error> {
    prepare(base, schema, delta, sealed, base.pages.reads_blobs())
}

pub(super) fn prepare(
    base: &DbRoot,
    schema: &Schema,
    delta: &RootDelta,
    sealed: Option<Snapshot>,
    publish_spills: bool,
) -> Result<Staged, Error> {
    let mut staged = Staged::new();
    let delta = delta.warmed(base.home_rows.pages())?;
    match &*delta {
        RootDelta::Transaction {
            ops,
            writes,
            effects,
        } => {
            let mut next = base.next_branch;
            let mut sealed = sealed;
            for (index, op) in ops.iter().enumerate() {
                if index != 0 && matches!(op, RefOp::PublishCommit(_) | RefOp::MoveRef { .. }) {
                    return Err(Error::Corrupt("landing must lead ref transaction"));
                }
                match op {
                    RefOp::PublishCommit(commit) => {
                        stage_commit(
                            base,
                            schema,
                            commit,
                            sealed.take(),
                            publish_spills,
                            &mut staged,
                        )?;
                    }
                    RefOp::MoveRef { branch, movement } => {
                        stage_move(base, schema, branch, movement, &mut staged)?
                    }
                    RefOp::OpenRef {
                        feature,
                        branch,
                        from,
                        origin,
                        durability,
                        gesture_of,
                        pinned,
                        ceiling,
                    } => {
                        staged.footprint.push(*from);
                        Opened {
                            feature: *feature,
                            branch: *branch,
                            from: *from,
                            origin: *origin,
                            durability: *durability,
                            gesture_of: *gesture_of,
                            pinned: *pinned,
                            ceiling: *ceiling,
                        }
                        .stage(base, schema, &mut staged, &mut next)?;
                    }
                    RefOp::CloseRef { branch } => {
                        staged.current(base, *branch)?;
                        staged.footprint.push(*branch);
                        retire_branch(&mut staged, *branch);
                    }
                    RefOp::UpdateGestureLink { branch, gesture } => {
                        edit_ref(
                            base,
                            &mut staged,
                            *branch,
                            Movement::UpdateGestureLink(*gesture),
                        )?;
                    }
                    RefOp::SetSharing { branch, sharing } => {
                        edit_ref(base, &mut staged, *branch, Movement::SetSharing(*sharing))?;
                    }
                }
            }
            let origin = match staged.branch {
                Some(branch) => (branch, staged.current(base, branch)?.clock),
                None => (MAIN, 0),
            };
            let mut home = delta.commit().map(|c| c.home.clone()).unwrap_or_default();
            home.extend_from_slice(writes);
            if publish_spills {
                super::spills::release_memos(&mut home);
            }
            let mut intents = delta
                .commit()
                .map(|c| c.effects.clone())
                .unwrap_or_default();
            intents.extend_from_slice(effects);
            if intents.len() > usize::from(u16::MAX) + 1 {
                return Err(Error::Corrupt("effect ordinal overflow"));
            }
            let node = staged.steps.iter().find_map(|step| {
                if let Step::Graph(Node::Staged(n)) = step {
                    Some(n)
                } else {
                    None
                }
            });
            let signed = if let Some(n) = node
                && let Some(meta) = n.meta.account()
                && let Some(action) = &meta.signed
            {
                let nonce = crate::constraints::action_nonce_key(action.digest);
                if n.branch != origin.0
                    || n.parents.len() != 2
                    || n.kind != crate::git::CommitKind::Merge
                    || !home.iter().any(|w| w.key == nonce && w.after.is_some())
                {
                    return Err(Error::Corrupt("signed merge"));
                }
                Some((action, meta.actor, n.id))
            } else {
                None
            };
            crate::rows::KeyedReceiptRow::bind_merge(&mut home, signed, intents.len())?;
            staged.steps.push(Step::Home {
                writes: home,
                effects: intents,
                origin,
            });
        }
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
                    let parent = transition(reference, Movement::UpdateGestureLink(None))?;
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

fn edit_ref(
    base: &DbRoot,
    staged: &mut Staged,
    branch: BranchId,
    movement: Movement,
) -> Result<(), Error> {
    let next = transition(&staged.current(base, branch)?, movement)?;
    if base.branches.contains_key(&branch) {
        staged.footprint.push(branch);
    }
    staged.steps.push(Step::Ref(branch, Some(next)));
    Ok(())
}

fn stage_move(
    base: &DbRoot,
    schema: &Schema,
    branch: &BranchId,
    movement: &Move,
    staged: &mut Staged,
) -> Result<(), Error> {
    let reference = *base.reference(*branch)?;
    let before = base.head(*branch)?.snapshot.rows.clone();

    let mut moved = match *movement {
        Move::Undo { to } => transition(&reference, Movement::Undo { to })?,
        Move::Redo { to } => transition(&reference, Movement::Redo { to })?,
        Move::FastForward {
            source,
            to,
            reconciled,
        } => {
            staged.footprint.push(source);
            let clock = reference.clock.max(base.commit(to)?.clock);
            // A fast-forward replaces rows without a commit of this
            // branch, so it counts as a rewind for read validation.
            let mut moved = transition(&reference, Movement::Merge { head: to, clock })?;
            moved.rewinds += 1;
            moved.reconciled = reconciled;
            moved
        }
    };
    let after = base.commit(moved.head)?;
    if matches!(movement, Move::Undo { .. } | Move::Redo { .. }) {
        staged.rewind = Some(*branch);
        moved.reconciled = after.reconciled;
    }
    staged.steps.push(Step::Ref(*branch, Some(moved)));
    staged.changes = before.move_changes(&after.snapshot.rows)?;
    if moved.head != reference.head && !schema.derived().is_empty() {
        let mut entry = match movement {
            Move::FastForward { source, .. } => base
                .derived
                .entry(*source)
                .filter(|entry| entry.head() == moved.head)
                .cloned(),
            Move::Undo { .. } | Move::Redo { .. } => base.move_derived(
                schema,
                *branch,
                moved.head,
                matches!(movement, Move::Redo { .. }),
                |node| staged.steps.push(Step::Graph(Node::Retain(node))),
            )?,
        };
        // A ref move carries the graph, never a gesture's settlement proof.
        if let Some(head) = &mut entry {
            head.gesture = None;
        }
        staged.steps.push(Step::Derived(*branch, entry));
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
    staged.footprint.push(*branch);
    Ok(())
}

fn stage_commit(
    base: &DbRoot,
    schema: &Schema,
    commit: &CommitPayload,
    mut sealed: Option<Snapshot>,
    publish_spills: bool,
    staged: &mut Staged,
) -> Result<(), Error> {
    let reference = *base.reference(commit.branch)?;
    if !reference.is_live()
        && commit
            .home
            .iter()
            .any(|w| !super::tx_home::local_commit_write(w, &reference))
    {
        return Err(Error::EffectPosture {
            branch: commit.branch,
        });
    }
    let (id, parents, clock) = commit.identity(base)?;
    let head = base.graph.get(reference.head)?;
    let on_original_head = sealed.is_some();
    let changes = match sealed.as_mut().and_then(|s| s.sealed_changes.take()) {
        Some(changes) if changes.len() == commit.writes.len() => {
            std::sync::Arc::unwrap_or_clone(changes)
        }
        _ => changes_of(&head.snapshot.rows, &commit.writes)?,
    };
    if !reference.is_live() {
        super::stages::check_sealed_transfer(base, commit, &changes)?;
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
                gesture: None,
                derived_meta: None,
                sealed_changes: None,
            }
        }
    };
    let mut derived_delta = None;
    if !schema.derived().is_empty() {
        use crate::derived::BranchDerived;
        let previous = base
            .derived
            .entry(commit.branch)
            .filter(|entry| entry.head() == reference.head);
        let before = &head.snapshot.rows;
        let mut delta = if on_original_head {
            commit.derived.clone()
        } else {
            commit.derived.receiving(
                previous,
                schema,
                (before, &snapshot.rows),
                &commit.writes,
                clock,
            )?
        };
        if publish_spills {
            delta.release_spills();
        }
        if previous.is_some() || head.clock == 0 {
            snapshot.release_derived();
        }
        let mut entry = match snapshot.derived.take() {
            Some(state) => Some(BranchDerived::from_state(
                id,
                &state,
                &base.pages,
                publish_spills,
            )?),
            None if previous.is_none() && head.clock != 0 => None,
            None => {
                let phase = changes
                    .iter()
                    .map(|change| change.phase)
                    .max()
                    .unwrap_or_default();
                let mut derived = BranchDerived::advanced(
                    previous,
                    &base.pages,
                    &delta,
                    (id, crate::rows::phase_stamp(clock, phase)),
                )?;
                let (deferred, footprints) = snapshot.derived_meta.take().map(|c| *c).unzip();
                derived.deferred = deferred.unwrap_or(derived.deferred);
                derived.advance_footprints(
                    schema,
                    &snapshot.rows,
                    commit.writes.iter().map(|w| w.key),
                    footprints,
                )?;
                Some(derived)
            }
        };
        if !on_original_head {
            let requests = |n, id| {
                let target = crate::derived::Target::root(n, id);
                match &entry {
                    Some(head) => head.emissions(target),
                    None => Ok(delta.emissions(target)),
                }
            };
            crate::constraints::check_replayed_links(
                schema,
                before,
                &snapshot.rows,
                &changes,
                requests,
            )?;
            super::emissions::check_replayed_requests(schema, &snapshot.rows, &changes, requests)?;
        }
        if let Some(head) = &mut entry {
            head.gesture = snapshot.gesture.take();
        }
        derived_delta = delta.retain(before, &commit.writes)?;
        staged.steps.push(Step::Derived(commit.branch, entry));
    } else if !on_original_head {
        crate::constraints::check_replayed_links(
            schema,
            &head.snapshot.rows,
            &snapshot.rows,
            &changes,
            |_, _| Ok(None),
        )?;
    }
    if publish_spills {
        snapshot.rows = snapshot.rows.release_spills(&changes)?;
    }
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
            writes: Spilled::new(crate::rows::CommitWrite::from_slice(&commit.writes)),
            derived_delta,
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
    staged.footprint.push(commit.branch);
    staged.steps.push(Step::Ref(commit.branch, Some(moved)));
    staged.changes = changes;
    staged.commit = Some(id);
    staged.branch = Some(commit.branch);
    Ok(())
}
