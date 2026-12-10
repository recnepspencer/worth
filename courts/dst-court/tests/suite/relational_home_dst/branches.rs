//! Branch lifecycles: gestures adopted or cancelled, deletion and
//! sharing under protections, each refusal predicted by the model.

use dst_court::Trace;
use worth_authz::BranchProtection;
use worth_id::BranchId;
use worth_relational::{Error, Sharing, MAIN};

use super::edits::{apply, random_act};
use super::model::{Branch, Rows};
use super::{attempt_after, commit_of, landed, must, Crash, Sim, UNSEEN};

/// Opens a gesture, commits to it (and maybe to its parent meanwhile),
/// then adopts it as one commit or cancels it.
pub(super) fn gesture(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let parent = sim.branch();
    trace.op(step, format_args!("begin_gesture over {parent:?}"));
    let gesture = must(sim.home().begin_gesture(parent), "begin_gesture")?;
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
        trace.note(format_args!("  commit on {on:?}: {act:?}"));
        let mut tx = must(sim.home().begin(on, None), "begin")?;
        must(apply(&mut tx, &act), "gesture edit")?;
        let mut after = sim.model.clone();
        if on == parent {
            after.advance(parent, UNSEEN, rows.clone(), Vec::new(), None, None);
        }
        let receipt = landed(sim.home().commit(tx, None), &after)?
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
    }
    if sim.rng.chance(1, 4) {
        trace.note("  cancel_gesture");
        must(sim.home().cancel_gesture(gesture), "cancel_gesture")?;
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
    match attempt_after(sim.home().adopt_gesture(gesture, None, None), &after)? {
        Ok(receipt) if merged.conflicts.is_empty() && merged.orphans == 0 => {
            sim.model
                .land(parent, commit_of(&receipt), merged.rows, Vec::new(), None)
        }
        Err(Error::MergeConflicts { .. }) if !merged.conflicts.is_empty() => {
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

pub(super) fn delete(sim: &mut Sim, step: usize, trace: &mut Trace) -> Result<BranchId, Crash> {
    let branch = sim.branch();
    let forbidden = branch == MAIN || sim.model.branches[&branch].protection.forbids_delete();
    trace.op(
        step,
        format_args!("delete_branch {branch:?} forbidden={forbidden}"),
    );
    let mut after = sim.model.clone();
    after.branches.remove(&branch);
    match attempt_after(
        sim.home()
            .delete_branch(branch, |_| Ok::<_, worth_relational::Error>(())),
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
    attempt_after(sim.home().set_sharing(branch, sharing), &after)?
        .unwrap_or_else(|error| panic!("set_sharing refused: {error:?}"));
    sim.model = after;
    Ok(branch)
}
