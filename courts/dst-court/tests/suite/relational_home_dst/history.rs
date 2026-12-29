//! Branch history: forks under grant ceilings, merges (up to date,
//! fast-forward, three-way and criss-cross), undo and redo by undo group,
//! and cherry-pick and revert — each predicted exactly by the model,
//! refusals included.

use dst_court::Trace;
use worth_authz::{Ability, BranchProtection, Rights};
use worth_home::{ForkNote, MergeOptions, ReplayActor};
use worth_id::{BranchId, CommitId};
use worth_relational::{DurabilityPolicy, Error, ForkGrantCeiling, Sharing, MAIN};

use super::classes::OWNER;
use super::model::{changed, three_way, Branch, Effect, DIR, READ};
use super::{attempt_after, commit_of, edits, Crash, Sim, UNSEEN, UNSEEN_BRANCH};

pub(super) fn fork(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    if sim.model.branches.len() >= 5 {
        return edits::edit(sim, step, trace);
    }
    let from = sim.branch();
    let (ceiling, kept, name) = match sim.rng.index(3) {
        0 => (ForkGrantCeiling::inherit_all(), u8::MAX, "inherit_all"),
        1 => (ForkGrantCeiling::nothing(), 0, "nothing"),
        _ => (
            ForkGrantCeiling::at_most(Rights::of(&[Ability::Read])),
            READ,
            "at_most(Read)",
        ),
    };
    trace.op(step, format_args!("fork_under {from:?} ceiling={name}"));
    let source = sim.model.branches[&from].clone();
    let forbidden = source.protection.forbids_branch_from();
    let forked = |model: &mut super::Model, id: BranchId| {
        let branch = Branch {
            head: source.head,
            redo: None,
            sharing: Sharing::Private,
            group: 0,
            protection: source.protection,
        };
        model.branches.insert(id, branch);
        let grants = model.grants.branch.get(&from).cloned().unwrap_or_default();
        let clamped = grants
            .into_iter()
            .map(|(grant, bits)| (grant, bits & kept))
            .filter(|(_, bits)| *bits != 0)
            .collect();
        model.grants.branch.insert(id, clamped);
    };
    let mut after = sim.model.clone();
    forked(&mut after, UNSEEN_BRANCH);
    match attempt_after(
        sim.home().fork(
            from,
            worth_home::ForkPlan {
                durability: DurabilityPolicy::PowerLossDurable,
                ceiling,
                protection: worth_home::ForkProtection::Inherit,
                by: None,
            },
            ForkNote::None,
        ),
        &after,
    )? {
        Ok(id) if !forbidden => {
            assert!(
                !sim.model.branches.contains_key(&id),
                "a fork reused live branch id {id:?}"
            );
            forked(&mut sim.model, id);
            Ok(id)
        }
        Err(Error::Authz(worth_authz::Error::BranchFromForbidden { .. })) if forbidden => Ok(from),
        other => panic!("fork (forbidden={forbidden}) answered {other:?}"),
    }
}

fn other_branch(sim: &mut Sim, not: BranchId) -> Option<BranchId> {
    let others: Vec<BranchId> = sim
        .model
        .branches
        .keys()
        .copied()
        .filter(|branch| *branch != not)
        .collect();
    sim.rng.pick(&others).copied()
}

pub(super) fn merge(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let target = sim.branch();
    let Some(source) = other_branch(sim, target) else {
        return edits::edit(sim, step, trace);
    };
    let (into, from) = (sim.model.head(target), sim.model.head(source));
    let (bases, merged) = sim.model.plan_merge(into, from);
    let blocked =
        source != MAIN && super::schedule::transfers_definition(sim, target, &merged.rows);
    let (refs, src) = (&sim.model.branches[&target], &sim.model.branches[&source]);
    let refused = src.protection.forbids_merge_as_source()
        || refs.protection != BranchProtection::open()
        || refs.sharing != Sharing::Private;
    let (up_to_date, fast_forward) = (bases.contains(&from), bases.contains(&into));
    trace.op(
        step,
        format_args!("merge {source:?} into {target:?} bases={} ff={fast_forward} utd={up_to_date} conflicts={} orphans={} refused={refused}", bases.len(), merged.conflicts.len(), merged.orphans),
    );
    let mut after = sim.model.clone();
    if !blocked && fast_forward && !up_to_date {
        let reference = after.branches.get_mut(&target).expect("known");
        (reference.head, reference.redo) = (from, None);
    } else if !blocked && !up_to_date {
        after.advance(
            target,
            UNSEEN,
            merged.rows.clone(),
            Vec::new(),
            None,
            Some(from),
        );
    }
    match attempt_after(
        sim.home()
            .merge_branch(target, source, &MergeOptions::default(), None),
        &after,
    )? {
        Err(Error::EffectPosture { branch })
            if blocked
                && branch == target
                && merged.conflicts.is_empty()
                && merged.orphans == 0 => {}
        Ok(_) if blocked => panic!("merge transferred a schedule from a preview"),
        Ok(receipt) if !refused && up_to_date => {
            sim.tally.note("up-to-date merge");
            assert_eq!(
                commit_of(&receipt),
                Some(into),
                "an up-to-date merge keeps the head"
            );
        }
        Ok(receipt) if !refused && fast_forward => {
            assert_eq!(
                commit_of(&receipt),
                Some(from),
                "a fast-forward moves the head to the source"
            );
            sim.tally.note("fast-forward");
            sim.model = after;
        }
        Ok(receipt) if !refused && merged.conflicts.is_empty() && merged.orphans == 0 => {
            let id = commit_of(&receipt).expect("a merge commit");
            sim.tally.note("three-way merge");
            sim.model
                .advance(target, id, merged.rows, Vec::new(), None, Some(from));
        }
        Ok(receipt) => panic!(
            "merge landed {:?} although refused={refused} conflicts={:?} orphans={}",
            commit_of(&receipt),
            merged.conflicts,
            merged.orphans
        ),
        Err(Error::MergeConflicts { conflicts })
            if !up_to_date && !fast_forward && !merged.conflicts.is_empty() =>
        {
            // A disagreement on existence between both the heads and the
            // bases conflicts on presence and directory. When both heads
            // hold the entity, a placement dispute is one directory conflict
            // even if a base predates the entity. OWNER models both edge rows.
            sim.tally.note("merge conflict refusal");
            let doubled = merged
                .conflicts
                .iter()
                .filter(|(entity, aspect)| {
                    *aspect == OWNER
                        || (*aspect == DIR
                            && sim.model.rows(target).contains_key(&(*entity, DIR))
                                != sim.model.rows(source).contains_key(&(*entity, DIR))
                            && {
                                let mut present = bases.iter().map(|base| {
                                    sim.model.commits[base].rows.contains_key(&(*entity, DIR))
                                });
                                let first = present.next();
                                present.any(|exists| Some(exists) != first)
                            })
                })
                .count();
            if merged.orphans == 0 {
                assert_eq!(
                    conflicts,
                    merged.conflicts.len() + doubled,
                    "merge conflicts: model {:?}",
                    merged.conflicts
                );
            }
        }
        Err(Error::Authz(_) | Error::Schema(_)) if refused => {
            sim.tally.note("merge protection refusal");
        }
        // An aspect added to an entity the other side deleted conflicts;
        // like any conflict, it is reported before a protection refusal.
        Err(Error::MergeConflicts { .. }) if merged.orphans > 0 => {}
        Err(error) => panic!(
            "merge (refused={refused}, conflicts={:?}) refused: {error:?}",
            merged.conflicts
        ),
    }
    Ok(target)
}

pub(super) fn undo(
    sim: &mut Sim,
    branch: BranchId,
    step: usize,
    trace: &mut Trace,
) -> Result<BranchId, Crash> {
    let span = sim.model.undo_span(branch);
    let sent = span.as_ref().is_some_and(|(undone, _)| {
        sim.model
            .owned_effects(branch, undone)
            .any(|id| sim.model.effects[&id].was_sent())
    });
    trace.op(
        step,
        format_args!(
            "undo {branch:?} span={:?} sent={sent}",
            span.as_ref().map(|(undone, _)| undone.len())
        ),
    );
    let mut after = sim.model.clone();
    if let Some((undone, to)) = span.as_ref().filter(|_| !sent) {
        let reference = after.branches.get_mut(&branch).expect("known");
        (reference.redo, reference.head) = (Some(reference.redo.unwrap_or(reference.head)), *to);
        for effect in sim.model.owned_effects(branch, undone) {
            after.effects.insert(effect, Effect::Cancelled);
        }
    }
    match (
        attempt_after(
            sim.home().undo(
                &sim.home()
                    .expected_head(branch)
                    .expect("observe history head"),
                None,
            ),
            &after,
        )?,
        span,
    ) {
        (Ok(_), Some(_)) if !sent => {
            sim.tally.note("undo");
            sim.model = after;
        }
        (Err(Error::EffectAlreadySent { .. }), Some(_)) if sent => {
            sim.tally.note("sent effect undo refusal");
        }
        (Err(Error::NothingToUndo), None) => sim.tally.note("nothing to undo"),
        (other, span) => panic!("undo (span={span:?}, sent={sent}) answered {other:?}"),
    }
    Ok(branch)
}

pub(super) fn redo(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let span = sim.model.redo_span(branch);
    trace.op(
        step,
        format_args!(
            "redo {branch:?} span={:?}",
            span.as_ref().map(|(chain, _)| chain.len())
        ),
    );
    let mut after = sim.model.clone();
    if let Some((chain, to)) = &span {
        let reference = after.branches.get_mut(&branch).expect("known");
        let tip = reference.redo.expect("a redo span has a tip");
        (reference.head, reference.redo) = (*to, (*to != tip).then_some(tip));
        for effect in sim.model.owned_effects(branch, chain) {
            if after.effects[&effect] == Effect::Cancelled {
                after.effects.insert(effect, Effect::Pending);
            }
        }
    }
    match (
        attempt_after(
            sim.home()
                .expected_head(branch)
                .and_then(|head| sim.home().redo(&head, &head, None)),
            &after,
        )?,
        &span,
    ) {
        (Ok(_), Some(_)) => {
            sim.tally.note("redo");
            sim.model = after;
        }
        (Err(Error::NothingToRedo), None) => sim.tally.note("nothing to redo"),
        (other, span) => panic!("redo (span={span:?}) answered {other:?}"),
    }
    Ok(branch)
}

/// Cherry-picks (or reverts) a random commit that changed branch rows.
pub(super) fn replay(
    sim: &mut Sim,
    step: usize,
    trace: &mut Trace,
    reverse: bool,
) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let candidates: Vec<CommitId> = sim
        .model
        .commits
        .iter()
        .filter(|(_, node)| {
            node.parents
                .first()
                .is_some_and(|parent| sim.model.commits[parent].rows != node.rows)
        })
        .map(|(id, _)| *id)
        .collect();
    if candidates.is_empty() {
        return edits::edit(sim, step, trace);
    }
    let commit = *sim
        .rng
        .pick(&candidates)
        .expect("a pick from a non-empty pool");
    let node = &sim.model.commits[&commit];
    // A sent effect cannot be rewound: reverting its commit is refused
    // before any merge is attempted.
    let unrewindable = reverse
        && node
            .effects
            .iter()
            .any(|effect| sim.model.effects.get(effect).is_some_and(|e| e.was_sent()));
    let (before, after_rows) = (&*sim.model.commits[&node.parents[0]].rows, &*node.rows);
    let keys = changed(before, after_rows);
    let (base, source) = if reverse {
        (after_rows, before)
    } else {
        (before, after_rows)
    };
    let merged = three_way(&[base], sim.model.rows(branch), source, &keys);
    let blocked = branch != MAIN
        && (reverse || node.branch != MAIN)
        && super::schedule::transfers_definition(sim, branch, &merged.rows);
    let name = if reverse {
        "revert_commit"
    } else {
        "cherry_pick"
    };
    trace.op(
        step,
        format_args!(
            "{name} {commit} onto {branch:?} keys={} conflicts={} orphans={} unrewindable={unrewindable}",
            keys.len(),
            merged.conflicts.len(),
            merged.orphans
        ),
    );
    let mut after = sim.model.clone();
    if !unrewindable && !blocked {
        after.advance(branch, UNSEEN, merged.rows.clone(), Vec::new(), None, None);
    }
    let result = if reverse {
        sim.home()
            .revert_commit(branch, commit, ReplayActor::System, None)
    } else {
        sim.home()
            .cherry_pick(branch, commit, ReplayActor::System, None)
    };
    match attempt_after(result, &after)? {
        Err(Error::ExternalEffectCannotRewind {
            commit: refused, ..
        }) if unrewindable => {
            assert_eq!(refused, commit, "{name} refused another commit");
            sim.tally.note("sent effect revert refusal");
        }
        Ok(receipt) if unrewindable => {
            panic!("{name} rewound a sent effect in {:?}", commit_of(&receipt))
        }
        Err(error) if unrewindable => panic!("{name} of a sent effect answered {error:?}"),
        Err(Error::EffectPosture { branch: refused })
            if blocked
                && branch == refused
                && merged.conflicts.is_empty()
                && merged.orphans == 0 => {}
        Ok(_) if blocked => panic!("{name} changed a schedule on a preview"),
        Ok(receipt) if merged.conflicts.is_empty() && merged.orphans == 0 => {
            sim.tally
                .note(if reverse { "revert" } else { "cherry-pick" });
            sim.model
                .land(branch, commit_of(&receipt), merged.rows, Vec::new(), None)
        }
        Ok(receipt) => panic!(
            "{name} landed {:?} over conflicts {:?} / {} orphaned rows",
            commit_of(&receipt),
            merged.conflicts,
            merged.orphans
        ),
        Err(Error::MergeConflicts { conflicts }) if !merged.conflicts.is_empty() => {
            sim.tally.note("replay conflict refusal");
            if merged.orphans == 0 {
                assert_eq!(
                    conflicts,
                    merged.conflicts.len(),
                    "{name} conflicts: model {:?}",
                    merged.conflicts
                );
            }
        }
        Err(Error::MergeConflicts { .. }) if merged.orphans > 0 => {}
        Err(Error::Store(worth_store::Error::BlobMissing { .. }))
            if super::spills::unreached(&sim.model, commit) => {}
        Err(error) => panic!("{name} refused: {error:?}"),
    }
    Ok(branch)
}
