//! Replay the stockroom's workspace operations against the composed model.
use worth_dst::DstRunner;
use worth_query_host::facade::branches::BranchProtection;

use super::*;
use crate::semantic_git_trace::{self as trace, Held, Took};

struct WorkspaceTrace {
    generation: u64,
    pins: usize,
}

impl WorkspaceTrace {
    fn observed(&self, desk: &Desk, reply: &'static str) -> Held {
        let mut held = Held::reply(reply);
        // Read Store before cursor reconciliation can release a redundant pin.
        held.counter.insert("ws", (desk.pins() - self.pins) as i64);
        held.a.insert("ws", desk.on_hand("bolt") - 100);
        held.b
            .insert("ws", self.revision(desk.cursor().head) as i64);
        held.counter.insert("ws", (desk.pins() - self.pins) as i64);
        held
    }

    fn revision(&self, token: UndoHeadToken) -> u64 {
        token.generation() - self.generation
    }

    fn write(&self, runner: &mut DstRunner, desk: &Desk, amount: i64) {
        let value = desk.on_hand("bolt") - 100 + amount;
        desk.labelled("Receive", "bolt", Edit::Receive(amount));
        trace::answered(
            runner,
            Took {
                value,
                ..trace::only("WorkspaceEdit")
            },
            self.observed(desk, "Committed"),
        );
    }

    fn navigate(
        &self,
        runner: &mut DstRunner,
        desk: &Desk,
        expected: UndoHeadToken,
        backward: bool,
    ) {
        let result = if backward {
            desk.undo(expected)
        } else {
            desk.redo(expected)
        };
        let reply = match result {
            Ok(_) if backward => "Undone",
            Ok(_) => "Redone",
            Err(UndoDenial::HeadMoved { .. }) => "HeadMoved",
            Err(UndoDenial::SharedBranchRequiresRevert { .. }) => "SharedBranchRequiresRevert",
            Err(other) => panic!("unexpected workspace refusal: {other:?}"),
        };
        trace::answered(
            runner,
            Took {
                id: self.revision(expected),
                change: if backward { "undo" } else { "redo" },
                ..trace::only("NavigateWorkspaceUndo")
            },
            self.observed(desk, reply),
        );
    }
}

fn exercise(mut desk: Desk, runner: &mut DstRunner) {
    let model = WorkspaceTrace {
        generation: desk.cursor().head.generation(),
        pins: desk.pins(),
    };
    for _ in 0..3 {
        let amount = 1 + runner.rng().below(4) as i64;
        model.write(runner, &desk, amount);
    }
    let expected = desk.cursor().head;
    model.navigate(runner, &desk, expected, true);
    model.navigate(runner, &desk, expected, true);

    if desk.durable() {
        desk = desk.crashed();
        trace::reopened(runner, model.observed(&desk, "Reopened"));
    }
    model.navigate(runner, &desk, desk.cursor().head, false);
    model.navigate(runner, &desk, desk.cursor().head, true);
    let diverging = 5 + runner.rng().below(4) as i64;
    model.write(runner, &desk, diverging);

    let session = desk.session();
    session
        .branches()
        .set_protection(
            session.branch(),
            BranchProtection::protected().forbid_direct_writes(),
        )
        .expect("the owner protects the workspace");
    trace::answered(
        runner,
        trace::only("ProtectWorkspace"),
        model.observed(&desk, "Protected"),
    );
    model.navigate(runner, &desk, desk.cursor().head, true);
}

#[test]
fn workspace_undo_trace_refines_the_compound_reference_and_pin_transitions() {
    trace::run("workspace_undo_memory", 521, |runner| {
        exercise(Desk::open(None), runner)
    });
    trace::run("workspace_undo_directory", 522, |runner| {
        exercise(Desk::open(Some(home_path("trace"))), runner)
    });
}
