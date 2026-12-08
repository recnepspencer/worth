//! Replay observed tap, reference, wake and redo custody state from real Homes.
use std::convert::Infallible;

use serde_json::{json, Value};
use worth_dst::{DstRunner, Seed, Spec};
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome, diagnostics::TransactionTapConfig,
    undo::UndoWatchEvent, PreviewMode,
};

use super::*;

fn batch(session: &Session<'_>, key: u64, amount: i64) {
    let outcome = session
        .batch()
        .ordered()
        .run(key, |stages| {
            stages.push_stage::<ApplicationNoOutputGraph, _>(stock_edit(
                "bolt",
                Edit::Receive(amount),
            ));
            Ok::<(), Infallible>(())
        })
        .unwrap()
        .unwrap();
    assert!(matches!(
        outcome,
        WorthQueryEditEnvelopeOutcome::Committed(_)
    ));
}

fn apply(desk: &Desk, session: &Session<'_>, op: &str, head: UndoHeadToken, amount: i64) {
    match op {
        "action" => {
            session
                .run(stock_edit("bolt", Edit::Receive(amount)))
                .unwrap();
        }
        "batch" => batch(session, amount as u64, amount),
        "undo" => {
            session.undo().undo(head).unwrap();
        }
        "redo" => {
            session.undo().redo(head).unwrap();
        }
        "refused" => {
            assert!(session
                .run(stock_edit("bolt", Edit::Receive(-10_000)))
                .is_err());
        }
        "cancel" => {
            let owned = session.clone().into_owned();
            assert!(owned.undo().begin_group("Escape").unwrap().cancel().is_ok());
        }
        "gesture_adopt" => {
            let owned = session.clone().into_owned();
            let gesture = owned.undo().begin_group("Selected gesture").unwrap();
            gesture.adopt().map_err(|(_, denial)| denial).unwrap();
        }
        "gesture_unchanged" => {
            let owned = session.clone().into_owned();
            let gesture = owned.undo().begin_group("Inspect").unwrap();
            let settled = gesture
                .adopt_and_pin()
                .map_err(|(_, denial)| denial)
                .unwrap();
            assert!(matches!(
                settled,
                worth_query_host::facade::WorkspaceGestureAdoption::Unchanged { .. }
            ));
        }
        "preview_adopt" => {
            let preview = desk
                .session()
                .fork_preview("Selected", PreviewMode::RelationalOnly)
                .unwrap();
            desk.home.adopt_preview(preview).unwrap();
        }
        _ => unreachable!(),
    }
}

fn scenario(desk: Desk, runner: &mut DstRunner, named: bool) -> Vec<Value> {
    let session = desk.session();
    let session = if named {
        let side = super::named_gesture_court::create_side(&session);
        session.on_branch(side.branch())
    } else {
        session
    };
    let tap = desk
        .home
        .diagnostics()
        .subscribe_transactions(TransactionTapConfig::bounded(8).unwrap(), || {})
        .unwrap();
    let owned = session.clone().into_owned();
    let mut watch = owned.undo().watch().unwrap();
    let base_pins = desk.pins();
    let mut head = owned.undo().cursor().unwrap().head;
    let mut generation = 0;
    let mut rows = vec![json!({
        "op": "init", "generation": 0, "tapCount": 0, "tapGeneration": 0,
        "redoPin": false, "woke": false,
    })];
    let diverge = if runner.rng().below(2) == 0 {
        "action"
    } else {
        "batch"
    };
    let finish = if named {
        ["cancel", "gesture_unchanged", "gesture_adopt"]
    } else {
        ["cancel", "preview_adopt", "gesture_adopt"]
    }[runner.rng().below(3)];
    let (seventh, eighth) = if named {
        (finish, diverge)
    } else {
        (diverge, finish)
    };
    let steps = [
        "action", "action", "undo", "redo", "undo", "refused", seventh, eighth,
    ];
    for (index, op) in steps.into_iter().enumerate() {
        let amount = 1 + index as i64 + runner.rng().below(10) as i64;
        if named && op == "gesture_adopt" {
            let gesture = owned.undo().begin_group("Selected gesture").unwrap();
            gesture
                .run(stock_edit("bolt", Edit::Receive(amount)))
                .unwrap();
            gesture
                .run(stock_edit("bolt", Edit::Receive(amount)))
                .unwrap();
            // Measure settlement after both private edits have published.
            tap.drain_since(0);
            let _ = watch.try_recv();
            gesture.adopt().map_err(|(_, denial)| denial).unwrap();
        } else {
            apply(&desk, &session, op, head, amount);
        }
        // Observe the retained pin before reading a cursor, which can reconcile
        // an orphan pin and conceal a missed write-time release.
        let redo_pin = desk.pins() > base_pins;
        let wake = watch.try_recv();
        let actual = owned.undo().cursor().unwrap().head;
        generation += u64::from(actual != head);
        head = actual;
        let events = tap.drain_since(0).events;
        rows.push(json!({
            "op": op, "generation": generation, "tapCount": events.len(),
            "tapGeneration": events.last().filter(|event| event.resulting_head == Some(actual))
                .map_or(0, |_| generation),
            "redoPin": redo_pin, "woke": matches!(wake, Some(UndoWatchEvent::CursorChanged(cursor)) if cursor.head == actual),
        }));
    }
    let path = desk.path.clone();
    drop((watch, owned, session));
    drop(tap);
    desk.home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    if let Some(path) = path {
        std::fs::remove_dir_all(path).unwrap();
    }
    rows
}

#[test]
fn seeded_home_head_transitions_replay_against_workspace_undo() {
    let Some(output) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let output = PathBuf::from(output);
    std::fs::create_dir_all(&output).unwrap();
    std::thread::scope(|scope| {
        for lane in 0..4 {
            let output = &output;
            scope.spawn(move || emit_traces(output, (lane..256).step_by(4)));
        }
    });
}

fn emit_traces(output: &std::path::Path, seeds: impl Iterator<Item = u64>) {
    for seed in seeds {
        for medium in ["memory", "directory"] {
            let mut rows = None;
            DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
                let path = (medium == "directory").then(|| home_path(&format!("tap-seed-{seed}")));
                rows = Some(scenario(Desk::open(path), runner, seed % 2 == 1));
                Ok::<_, std::io::Error>(())
            })
            .unwrap();
            let states = rows.unwrap();
            let trace = json!({"#meta": {"format": "ITF"}, "states": states});
            std::fs::write(
                output.join(format!("workspace_undo_{medium}_{seed}.itf.json")),
                serde_json::to_vec(&trace).unwrap(),
            )
            .unwrap();
        }
    }
}
