//! A merge decides the invariants that read along relations over what it
//! lands, though no cell conflicts: two branches that each keep "no done
//! task waits on an open one" refuse to combine into a task done while
//! its blocker is open, whether the merge brings the task's state, the
//! blocker's, or the edge between them. Nothing lands on a refusal.

use worth_query_decl::EntityRef;
use worth_query_host::{BranchId, Error, Session, SnapshotRead, MAIN};

use super::fixture::{
    edit, plan_home, planner, refused_by, text, Plan, PlanEdit, PlanOp, PlanOps, Task, OWNER,
};

/// An owner's session on `main` holding tasks `a` and `b` (done as
/// given, `a` blocked by `b` when `edge`), and a `feature` branch forked
/// from it.
fn forked(
    (a_done, b_done): (bool, bool),
    edge: bool,
) -> (Session<Plan>, EntityRef<Task>, EntityRef<Task>, BranchId) {
    let owner = planner(&plan_home(), "owner", OWNER);
    let mut ops = vec![
        PlanOp::InsertTask {
            title: text("a"),
            done: a_done,
        },
        PlanOp::InsertTask {
            title: text("b"),
            done: b_done,
        },
    ];
    if edge {
        ops.push(PlanOp::BlockLastTasks);
    }
    let res = edit(
        &owner,
        PlanEdit {
            batch: PlanOps { ops },
        },
    )
    .unwrap();
    let (a, b) = (res.tasks[0], res.tasks[1]);
    let feature = owner.branches().create("feature").unwrap();
    (owner, a, b, feature)
}

/// Runs `on_feature` on `feature`, then `on_main` on `main`, then merges
/// `feature` into `main`; answers how the merge ended and whether `main`
/// kept its head.
fn merge_after(
    (owner, feature): (&Session<Plan>, BranchId),
    on_feature: impl FnOnce(&Session<Plan>),
    on_main: impl FnOnce(&Session<Plan>),
) -> (Result<(), Error>, bool) {
    owner.branches().switch(feature).unwrap();
    on_feature(owner);
    owner.branches().switch(MAIN).unwrap();
    on_main(owner);
    let head = owner.pin().unwrap().commit();
    let merged = owner
        .branches()
        .merge_branch(feature, None, None)
        .map(|_| ());
    (merged, owner.pin().unwrap().commit() == head)
}

fn refused_landing_nothing((merged, kept): (Result<(), Error>, bool)) {
    refused_by(
        merged,
        "plan.task_integrity",
        "a done task has an open blocker",
    );
    assert!(kept, "nothing landed on main");
}

fn set(session: &Session<Plan>, task: EntityRef<Task>, done: bool) {
    edit(
        session,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::SetTaskDone { task, done }],
            },
        },
    )
    .unwrap();
}

fn relate(session: &Session<Plan>, (a, b): (EntityRef<Task>, EntityRef<Task>)) {
    edit(
        session,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::BlockTask {
                    task: a,
                    blocker: b,
                }],
            },
        },
    )
    .unwrap();
}

#[test]
fn a_task_done_on_one_side_and_its_blocker_reopened_on_the_other_refuse_to_merge() {
    let (owner, a, b, feature) = forked((false, true), true);
    refused_landing_nothing(merge_after(
        (&owner, feature),
        |s| set(s, a, true),
        |s| set(s, b, false),
    ));
}

#[test]
fn an_edge_merged_onto_a_done_task_whose_blocker_reopened_is_refused() {
    let (owner, a, b, feature) = forked((false, true), false);
    refused_landing_nothing(merge_after(
        (&owner, feature),
        |s| relate(s, (a, b)),
        |s| {
            set(s, a, true);
            set(s, b, false);
        },
    ));
}

#[test]
fn a_blocker_reopened_on_one_side_and_related_on_the_other_refuse_to_merge() {
    let (owner, a, b, feature) = forked((true, true), false);
    refused_landing_nothing(merge_after(
        (&owner, feature),
        |s| set(s, b, false),
        |s| relate(s, (a, b)),
    ));
}

#[test]
fn a_blocker_deleted_on_one_side_and_related_on_the_other_lands_nothing() {
    let (owner, a, b, feature) = forked((true, true), false);
    let (merged, kept) = merge_after(
        (&owner, feature),
        |s| {
            edit(
                s,
                PlanEdit {
                    batch: PlanOps {
                        ops: vec![PlanOp::DeleteTask { task: b }],
                    },
                },
            )
            .unwrap();
        },
        |s| relate(s, (a, b)),
    );
    assert!(merged.is_err(), "an edge to a deleted task cannot land");
    assert!(kept, "nothing landed on main");
}

#[test]
fn merges_that_keep_every_task_behind_its_blockers_land() {
    let (owner, a, b, feature) = forked((false, false), true);
    let (merged, _) = merge_after(
        (&owner, feature),
        |s| set(s, b, true),
        |s| {
            edit(
                s,
                PlanEdit {
                    batch: PlanOps {
                        ops: vec![PlanOp::SetTaskTitle {
                            task: a,
                            title: text("renamed"),
                        }],
                    },
                },
            )
            .unwrap();
        },
    );
    merged.unwrap();
    set(&owner, a, true);
    let pinned = owner.pin().unwrap();
    assert!(pinned.row(a).unwrap().done && pinned.row(b).unwrap().done);
}
