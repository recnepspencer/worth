//! Declared invariants that read along relations hold on every commit:
//! a task cannot be done while a task it is blocked by is open, whether
//! the write marks it done, reopens its blocker, or adds the edge; one
//! draft may reopen a blocker it also detaches; a commit racing another
//! on the same head runs again when the neighbourhood its rule read moved;
//! and a refusal decided by a field the writer may not read says only what
//! the rule declares (S8).

use std::cell::Cell;

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{Acted, Run, SnapshotRead};

use super::fixture::{
    edit, plan_home, planner, refused_by, task, Affects, BlockedBy, ChangeOrder, Mentions, Note,
    Plan, PlanEdit, PlanPart as Part, Task, EDITOR, GATED,
};

const INTEGRITY: (&str, &str) = ("plan.task_integrity", "a done task has an open blocker");

type Planner = worth_query_host::Session<Plan>;

/// An editor's planning session with task `a` blocked by task `b`, done
/// as given, and a second session of the same editor.
fn blocked((a_done, b_done): (bool, bool)) -> (Planner, Planner, EntityRef<Task>, EntityRef<Task>) {
    let home = plan_home();
    let editor = planner(&home, "editor", EDITOR);
    let second = home.session(editor.principal()).unwrap();
    let (a, b) = edit(&editor, |w| {
        let (a, b) = (w.insert(task("a", a_done))?, w.insert(task("b", b_done))?);
        w.relate::<BlockedBy>(a, b)?;
        Ok((a, b))
    })
    .unwrap();
    (editor, second, a, b)
}

#[test]
fn marking_a_task_done_while_its_blocker_is_open_is_refused() {
    let (editor, _, a, b) = blocked((false, false));
    let (rule, message) = INTEGRITY;
    refused_by(edit(&editor, |w| w.set(a, Task::DONE, true)), rule, message);
    edit(&editor, |w| w.set(b, Task::DONE, true)).unwrap();
    edit(&editor, |w| w.set(a, Task::DONE, true)).unwrap();
    assert!(editor.pin().unwrap().row(a).unwrap().done);
}

#[test]
fn reopening_the_blocker_of_a_done_task_is_refused() {
    let (editor, _, a, b) = blocked((true, true));
    let (rule, message) = INTEGRITY;
    refused_by(
        edit(&editor, |w| w.set(b, Task::DONE, false)),
        rule,
        message,
    );
    edit(&editor, |w| w.set(a, Task::DONE, false)).unwrap();
    edit(&editor, |w| w.set(b, Task::DONE, false)).unwrap();
}

#[test]
fn blocking_a_done_task_on_an_open_one_is_refused() {
    let editor = planner(&plan_home(), "editor", EDITOR);
    let (a, b) = edit(&editor, |w| {
        Ok((w.insert(task("a", true))?, w.insert(task("b", false))?))
    })
    .unwrap();
    let (rule, message) = INTEGRITY;
    refused_by(
        edit(&editor, |w| w.relate::<BlockedBy>(a, b)),
        rule,
        message,
    );
    edit(&editor, |w| w.relate::<BlockedBy>(b, a)).unwrap();
    let note = edit(&editor, |w| {
        w.insert(Note {
            text: super::fixture::text("see a"),
        })
    })
    .unwrap();
    edit(&editor, |w| w.relate::<Mentions>(note, b)).unwrap();
}

#[test]
fn one_draft_may_reopen_a_blocker_it_also_detaches() {
    let (editor, _, a, b) = blocked((true, true));
    edit(&editor, |w| {
        w.set(b, Task::DONE, false)?;
        w.unrelate::<BlockedBy>(a, b)
    })
    .unwrap();
    let (rule, message) = INTEGRITY;
    refused_by(
        edit(&editor, |w| {
            w.relate::<BlockedBy>(a, b)?;
            w.unrelate::<BlockedBy>(a, b)?;
            w.relate::<BlockedBy>(a, b)
        }),
        rule,
        message,
    );
}

/// Runs `inside` once, on the first attempt of the write it is called from.
fn once(fired: &Cell<bool>, inside: impl FnOnce()) {
    if !fired.replace(true) {
        inside();
    }
}

#[test]
fn a_reopen_racing_its_dependent_marked_done_runs_again_and_is_refused() {
    let (first, second, a, b) = blocked((false, true));
    let fired = Cell::new(false);
    let reopened = first
        .act::<PlanEdit, _>(Run::Fresh, first.principal(), None, |w| {
            once(&fired, || {
                edit(&second, |w| w.set(a, Task::DONE, true)).unwrap();
            });
            w.set(b, Task::DONE, false)
        })
        .and_then(Acted::executed);
    let (rule, message) = INTEGRITY;
    refused_by(reopened, rule, message);
    let pinned = first.pin().unwrap();
    assert!(pinned.row(a).unwrap().done && pinned.row(b).unwrap().done);
}

#[test]
fn a_reopen_racing_a_new_dependent_edge_runs_again_and_is_refused() {
    let home = plan_home();
    let editor = planner(&home, "editor", EDITOR);
    let (a, b) = edit(&editor, |w| {
        Ok((w.insert(task("a", true))?, w.insert(task("b", true))?))
    })
    .unwrap();
    let second = home.session(editor.principal()).unwrap();
    let fired = Cell::new(false);
    let reopened = editor
        .act::<PlanEdit, _>(Run::Fresh, editor.principal(), None, |w| {
            once(&fired, || {
                edit(&second, |w| w.relate::<BlockedBy>(a, b)).unwrap();
            });
            w.set(b, Task::DONE, false)
        })
        .and_then(Acted::executed);
    let (rule, message) = INTEGRITY;
    refused_by(reopened, rule, message);
}

/// A writer on a part affected by one open change order of `risk`, who
/// may write rows but not read their sensitive fields; answers how
/// releasing the part ended.
fn release_under_hidden_risk(risk: i64) -> Result<(), worth_query_host::Error> {
    let home = plan_home();
    let editor = planner(&home, "editor", EDITOR);
    let part = edit(&editor, |w| {
        let part = w.insert(Part { released: false })?;
        let order = w.insert(ChangeOrder { open: true, risk })?;
        w.relate::<Affects>(order, part)?;
        Ok(part)
    })
    .unwrap();
    let writer = planner(&home, "writer", &[Ability::Read, Ability::Write]);
    assert!(
        writer.pin().unwrap().view(part).is_ok(),
        "the writer reads the part"
    );
    edit(&writer, |w| w.set(part, Part::RELEASED, true))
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
