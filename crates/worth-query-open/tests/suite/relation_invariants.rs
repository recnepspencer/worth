//! Declared invariants that read along relations hold on every commit:
//! a task cannot be done while a task it is blocked by is open, whether
//! the write marks it done, reopens its blocker, or adds the edge; one
//! draft may reopen a blocker it also detaches; a commit racing another
//! on the same head runs again when the neighbourhood its rule read moved;
//! and a refusal decided by a field the writer may not read says only what
//! the rule declares (S8).

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::SnapshotRead;

use super::fixture::{
    edit, plan_home, plan_home_with, planner, refused_by, text, Plan, PlanEdit, PlanOp, PlanOps,
    PlanRace, PlanResult, Task, EDITOR, GATED,
};

const INTEGRITY: (&str, &str) = ("plan.task_integrity", "a done task has an open blocker");

type Planner = worth_query_host::Session<Plan>;

fn run(session: &Planner, ops: Vec<PlanOp>) -> Result<PlanResult, worth_query_host::Error> {
    edit(
        session,
        PlanEdit {
            batch: PlanOps { ops },
        },
    )
}

/// An editor's planning session with task `a` blocked by task `b`, done
/// as given, and a second session of the same editor.
fn blocked((a_done, b_done): (bool, bool)) -> (Planner, Planner, EntityRef<Task>, EntityRef<Task>) {
    let home = plan_home();
    let editor = planner(&home, "editor", EDITOR);
    let second = home.session(editor.principal()).unwrap();
    let res = run(
        &editor,
        vec![
            PlanOp::InsertTask {
                title: text("a"),
                done: a_done,
            },
            PlanOp::InsertTask {
                title: text("b"),
                done: b_done,
            },
            PlanOp::BlockLastTasks,
        ],
    )
    .unwrap();
    (editor, second, res.tasks[0], res.tasks[1])
}

#[test]
fn marking_a_task_done_while_its_blocker_is_open_is_refused() {
    let (editor, _, a, b) = blocked((false, false));
    let (rule, message) = INTEGRITY;
    refused_by(
        run(
            &editor,
            vec![PlanOp::SetTaskDone {
                task: a,
                done: true,
            }],
        ),
        rule,
        message,
    );
    run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: b,
            done: true,
        }],
    )
    .unwrap();
    run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: a,
            done: true,
        }],
    )
    .unwrap();
    assert!(editor.pin().unwrap().row(a).unwrap().done);
}

#[test]
fn reopening_the_blocker_of_a_done_task_is_refused() {
    let (editor, _, a, b) = blocked((true, true));
    let (rule, message) = INTEGRITY;
    refused_by(
        run(
            &editor,
            vec![PlanOp::SetTaskDone {
                task: b,
                done: false,
            }],
        ),
        rule,
        message,
    );
    run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: a,
            done: false,
        }],
    )
    .unwrap();
    run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: b,
            done: false,
        }],
    )
    .unwrap();
}

#[test]
fn blocking_a_done_task_on_an_open_one_is_refused() {
    let editor = planner(&plan_home(), "editor", EDITOR);
    let res = run(
        &editor,
        vec![
            PlanOp::InsertTask {
                title: text("a"),
                done: true,
            },
            PlanOp::InsertTask {
                title: text("b"),
                done: false,
            },
        ],
    )
    .unwrap();
    let (a, b) = (res.tasks[0], res.tasks[1]);
    let (rule, message) = INTEGRITY;
    refused_by(
        run(
            &editor,
            vec![PlanOp::BlockTask {
                task: a,
                blocker: b,
            }],
        ),
        rule,
        message,
    );
    run(
        &editor,
        vec![PlanOp::BlockTask {
            task: b,
            blocker: a,
        }],
    )
    .unwrap();
    let note = run(
        &editor,
        vec![PlanOp::InsertNote {
            text: text("see a"),
        }],
    )
    .unwrap()
    .notes[0];
    run(&editor, vec![PlanOp::MentionTask { note, task: b }]).unwrap();
}

#[test]
fn one_draft_may_reopen_a_blocker_it_also_detaches() {
    let (editor, _, a, b) = blocked((true, true));
    run(
        &editor,
        vec![
            PlanOp::SetTaskDone {
                task: b,
                done: false,
            },
            PlanOp::UnblockTask {
                task: a,
                blocker: b,
            },
        ],
    )
    .unwrap();
    let (rule, message) = INTEGRITY;
    refused_by(
        run(
            &editor,
            vec![
                PlanOp::BlockTask {
                    task: a,
                    blocker: b,
                },
                PlanOp::UnblockTask {
                    task: a,
                    blocker: b,
                },
                PlanOp::BlockTask {
                    task: a,
                    blocker: b,
                },
            ],
        ),
        rule,
        message,
    );
}

#[test]
fn a_reopen_racing_its_dependent_marked_done_runs_again_and_is_refused() {
    let race = PlanRace::default();
    let home = plan_home_with(race.clone());
    let editor = planner(&home, "editor", EDITOR);
    let second = home.session(editor.principal()).unwrap();
    let res = run(
        &editor,
        vec![
            PlanOp::InsertTask {
                title: text("a"),
                done: false,
            },
            PlanOp::InsertTask {
                title: text("b"),
                done: true,
            },
            PlanOp::BlockLastTasks,
        ],
    )
    .unwrap();
    let (a, b) = (res.tasks[0], res.tasks[1]);
    race.arm(move || {
        run(
            &second,
            vec![PlanOp::SetTaskDone {
                task: a,
                done: true,
            }],
        )
        .unwrap();
    });
    let reopened = run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: b,
            done: false,
        }],
    );
    let (rule, message) = INTEGRITY;
    refused_by(reopened, rule, message);
    let pinned = editor.pin().unwrap();
    assert!(pinned.row(a).unwrap().done && pinned.row(b).unwrap().done);
}

#[test]
fn a_reopen_racing_a_new_dependent_edge_runs_again_and_is_refused() {
    let race = PlanRace::default();
    let home = plan_home_with(race.clone());
    let editor = planner(&home, "editor", EDITOR);
    let res = run(
        &editor,
        vec![
            PlanOp::InsertTask {
                title: text("a"),
                done: true,
            },
            PlanOp::InsertTask {
                title: text("b"),
                done: true,
            },
        ],
    )
    .unwrap();
    let (a, b) = (res.tasks[0], res.tasks[1]);
    let second = home.session(editor.principal()).unwrap();
    race.arm(move || {
        run(
            &second,
            vec![PlanOp::BlockTask {
                task: a,
                blocker: b,
            }],
        )
        .unwrap();
    });
    let reopened = run(
        &editor,
        vec![PlanOp::SetTaskDone {
            task: b,
            done: false,
        }],
    );
    let (rule, message) = INTEGRITY;
    refused_by(reopened, rule, message);
}

/// A writer on a part affected by one open change order of `risk`, who
/// may write rows but not read their sensitive fields; answers how
/// releasing the part ended.
fn release_under_hidden_risk(risk: i64) -> Result<(), worth_query_host::Error> {
    let home = plan_home();
    let editor = planner(&home, "editor", EDITOR);
    let part = run(
        &editor,
        vec![
            PlanOp::InsertPart { released: false },
            PlanOp::InsertChangeOrder { open: true, risk },
            PlanOp::AffectLastOrderOnLastPart,
        ],
    )
    .unwrap()
    .parts[0];
    let writer = planner(&home, "writer", &[Ability::Read, Ability::Write]);
    assert!(
        writer.pin().unwrap().view(part).is_ok(),
        "the writer reads the part"
    );
    run(
        &writer,
        vec![PlanOp::SetPartReleased {
            part,
            released: true,
        }],
    )
    .map(drop)
}

#[test]
fn a_refusal_decided_by_a_hidden_neighbour_field_says_only_the_declared_message() {
    let (low, seven, nine) = (
        release_under_hidden_risk(1),
        release_under_hidden_risk(7),
        release_under_hidden_risk(9),
    );
    low.unwrap();
    let (seven, nine) = (seven.unwrap_err(), nine.unwrap_err());
    assert_eq!(
        seven.to_string(),
        nine.to_string(),
        "twin worlds refuse alike"
    );
    let shown = format!("{seven} {seven:?}");
    assert!(!shown.contains('7') && !shown.contains('9'), "{shown}");
    refused_by(Err::<(), _>(seven), "plan.release_gate", GATED);
}
