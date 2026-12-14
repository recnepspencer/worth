//! Branch lifecycles: gestures adopted or cancelled, deletion and
//! sharing under protections, each refusal predicted by the model.

use dst_court::Trace;
use worth_authz::BranchProtection;
use worth_home::ReplayActor;
use worth_id::{BranchId, EntityId};
use worth_relational::{Error, Sharing, MAIN};
use worth_value::Value;

use super::edits::{apply, apply_model, of_table, random_act, Act};
use super::model::{Branch, Model, Rows};
use super::{attempt_after, commit_of, landed, must, Crash, Sim, CELL, UNSEEN, VALUE};

/// Opens a gesture, commits to it (and maybe to its parent meanwhile, at
/// times setting one value apart on both), then adopts it as one commit or
/// cancels it.
pub(super) fn gesture(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let parent = sim.branch();
    trace.op(step, format_args!("begin_gesture over {parent:?}"));
    let gesture = must(sim.home().begin_gesture(parent, None), "begin_gesture")?;
    let mut working = sim.model.clone();
    let head = working.head(parent);
    working.branches.insert(
        gesture,
        Branch {
            head,
            redo: None,
            sharing: Sharing::Private,
            group: 0,
            protection: BranchProtection::open(),
        },
    );
    for _ in 0..sim.rng.range(1, 3) {
        let on = if sim.rng.chance(1, 4) {
            parent
        } else {
            gesture
        };
        let mut rows: Rows = (**working.rows(on)).clone();
        let act = random_act(sim, &mut rows);
        commit_on(sim, (parent, on), (act, rows), &mut working, trace)?;
    }
    // A value both sides set apart, so adopting the gesture conflicts.
    let on_parent = of_table(working.rows(parent), CELL);
    let shared: Vec<EntityId> = (of_table(working.rows(gesture), CELL).into_iter())
        .filter(|cell| on_parent.contains(cell))
        .collect();
    let contested = sim.rng.chance(1, 3).then(|| sim.rng.pick(&shared).copied());
    if let Some(entity) = contested.flatten() {
        for (on, value) in [(gesture, 1), (parent, 2)] {
            let mut rows: Rows = (**working.rows(on)).clone();
            let fields = vec![Value::Int(-value)];
            let act = Act::Put {
                entity,
                aspect: VALUE,
                fields,
            };
            apply_model(&mut rows, &act);
            commit_on(sim, (parent, on), (act, rows), &mut working, trace)?;
        }
    }
    if sim.rng.chance(1, 4) {
        trace.note("  cancel_gesture");
        must(sim.home().cancel_gesture(gesture), "cancel_gesture")?;
        sim.tally.note("gesture cancel");
        return Ok(parent);
    }
    let (_, merged) = working.plan_merge(working.head(parent), working.head(gesture));
    trace.note(format_args!(
        "  adopt_gesture conflicts={} orphans={}",
        merged.conflicts.len(),
        merged.orphans
    ));
    let mut after = sim.model.clone();
    after.advance(parent, UNSEEN, merged.rows.clone(), Vec::new(), None, None);
    match attempt_after(
        sim.home().adopt_gesture(gesture, ReplayActor::System, None),
        &after,
    )? {
        Ok(receipt) if merged.conflicts.is_empty() && merged.orphans == 0 => {
            sim.tally.note("gesture adopt");
            sim.model
                .land(parent, commit_of(&receipt), merged.rows, Vec::new(), None)
        }
        Err(Error::MergeConflicts { .. }) if !merged.conflicts.is_empty() => {
            sim.tally.note("gesture conflict refusal");
            must(sim.home().cancel_gesture(gesture), "cancel_gesture").map(drop)?
        }
        Err(Error::MergeConflicts { .. }) if merged.orphans > 0 => {
            must(sim.home().cancel_gesture(gesture), "cancel_gesture").map(drop)?
        }
        other => panic!(
            "adopt_gesture (conflicts={:?}) answered {other:?}",
            merged.conflicts
        ),
    }
    Ok(parent)
}

/// Commits `act`, leaving `rows`, on `on`: the gesture over `parent`, or
/// `parent` itself, which the model then holds too.
fn commit_on(
    sim: &mut Sim,
    (parent, on): (BranchId, BranchId),
    (act, rows): (Act, Rows),
    working: &mut Model,
    trace: &mut Trace,
) -> Result<(), Crash> {
    trace.note(format_args!("  commit on {on:?}: {act:?}"));
    let mut tx = must(sim.home().begin(on, None), "begin")?;
    must(apply(&mut tx, &act), "gesture edit")?;
    let mut after = sim.model.clone();
    if on == parent {
        after.advance(parent, UNSEEN, rows.clone(), Vec::new(), None, None);
    }
    let receipt = landed(sim.home().commit(tx), &after)?
        .unwrap_or_else(|error| panic!("gesture edit refused: {error:?}"));
    working.land(on, commit_of(&receipt), rows, Vec::new(), None);
    if on == parent {
        sim.model.land(
            parent,
            commit_of(&receipt),
            (**working.rows(parent)).clone(),
            Vec::new(),
            None,
        );
    }
    Ok(())
}

pub(super) fn delete(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let forbidden = branch == MAIN || sim.model.branches[&branch].protection.forbids_delete();
    trace.op(
        step,
        format_args!("delete_branch {branch:?} forbidden={forbidden}"),
    );
    let mut after = sim.model.clone();
    after.branches.remove(&branch);
    after.grants.branch.remove(&branch);
    for (id, state) in &mut after.effects {
        if after.origins[id] == branch && *state == super::model::Effect::Pending {
            *state = super::model::Effect::Cancelled;
        }
    }
    match attempt_after(
        sim.home()
            .delete_branch(branch, None, worth_home::DeleteNote::None),
        &after,
    )? {
        Ok(_) if !forbidden => {
            sim.model = after;
            Ok(MAIN)
        }
        Err(Error::MainBranch | Error::Authz(worth_authz::Error::DeleteForbidden { .. }))
            if forbidden =>
        {
            Ok(branch)
        }
        other => panic!("delete_branch (forbidden={forbidden}) answered {other:?}"),
    }
}

pub(super) fn share(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let open = BranchProtection::open();
    let protections = [
        open.share_workspace(),
        open.forbid_delete(),
        open.forbid_branch_from(),
        open.forbid_merge_as_source(),
        open.forbid_merge_into().forbid_delete(),
    ];
    let sharing = if sim.rng.chance(1, 3) {
        Sharing::Private
    } else {
        Sharing::Shared(
            *sim.rng
                .pick(&protections)
                .expect("a pick from a non-empty pool"),
        )
    };
    trace.op(step, format_args!("set_sharing {branch:?} {sharing:?}"));
    let mut after = sim.model.clone();
    let reference = after.branches.get_mut(&branch).expect("known");
    reference.sharing = sharing;
    reference.redo = None;
    reference.protection = match sharing {
        Sharing::Private => open,
        Sharing::Shared(protection) => protection,
    };
    attempt_after(sim.home().set_sharing(branch, sharing, None), &after)?
        .unwrap_or_else(|error| panic!("set_sharing refused: {error:?}"));
    sim.model = after;
    Ok(branch)
}
