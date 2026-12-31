//! History retention beside live sessions and beside itself: undos on two
//! branches prune at once without leaving the home short of the lines it
//! retains, and a session never ends up standing on a line pruned while it
//! was stepping there.

use std::sync::Arc;
use std::thread;

use worth_query_host::{Acted, BranchId, Error, HistoryStep, Home, RedoOffer, Run, Session};
use worth_query_open::{RamDisk, RamMedia};

use super::bookmark_races::race_clock;
use super::fixture::{config, config_at, open_on, part, principal, Cad, Edit, EDITOR};

fn edit(session: &Session<Cad>, name: &str) {
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert(part(name, 0, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// Two sessions of one editor, the second on a branch of its own.
fn on_two_branches(home: &Home<Cad>) -> (Session<Cad>, Session<Cad>) {
    let editor = principal(home, "editor", EDITOR);
    let (main, other) = (home.session(editor).unwrap(), home.session(editor).unwrap());
    let branch = other.branches().create("other").unwrap();
    other.branches().switch(branch).unwrap();
    (main, other)
}

#[test]
fn undos_pruning_at_once_on_two_branches_always_leave_a_line() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let (main, other) = on_two_branches(&home);
    for round in 0..200 {
        edit(&main, &format!("main {round}"));
        edit(&other, &format!("other {round}"));
        thread::scope(|scope| {
            scope.spawn(|| other.undo(&other.branch_head().unwrap()).unwrap());
            main.undo(&main.branch_head().unwrap()).unwrap();
        });
        let lines = main.lines().unwrap();
        assert!(!lines.is_empty(), "round {round} pruned every line");
    }
}

/// Make the keeper a distinct future from the current redo tip.
fn ahead(session: &Session<Cad>, line: BranchId) -> RedoOffer {
    let original = session.branch().unwrap();
    session.checkout_history(line).unwrap();
    edit(session, "further");
    session.checkout_history(original).unwrap();
    session
        .redo_choices(&session.branch_head().unwrap())
        .unwrap()
        .into_iter()
        .find(|o| o.line() == line)
        .unwrap()
}

fn step(
    session: &Session<Cad>,
    line: BranchId,
    offer: Option<RedoOffer>,
) -> Result<HistoryStep, Error> {
    match offer {
        Some(offer) => session.redo_to(&offer),
        None => session.checkout_history(line),
    }
}

#[test]
fn a_prune_during_a_step_onto_a_line_either_finds_it_claimed_or_refuses_the_step() {
    // The clock readings a step makes, and whether the prune arriving at
    // each finds the line already claimed by the stepping session.
    for (redoing, reading, claimed) in [
        (false, 0, false),
        (false, 1, false),
        (true, 0, false),
        (true, 1, false),
        (true, 2, true),
    ] {
        let clock = race_clock();
        let home = open_on(
            RamMedia::new(&RamDisk::new()),
            config_at(Arc::clone(&clock) as _).delivery(worth_query_open::DeliveryPolicy {
                recent_steps: 1,
                ..Default::default()
            }),
        );
        let (tested, racing) = on_two_branches(&home);
        let stood = tested.branch().unwrap();
        edit(&tested, "kept");
        tested.undo(&tested.branch_head().unwrap()).unwrap();
        let line = tested.lines().unwrap()[0].line();
        let offer = redoing.then(|| ahead(&tested, line));
        clock.arm(reading, move || {
            edit(&racing, "newer");
            racing.undo(&racing.branch_head().unwrap()).unwrap();
        });
        let stepped = step(&tested, line, offer);
        assert!(clock.ran(), "the step reads the clock at {reading}");
        let lines = tested.lines().unwrap();
        assert_eq!(lines.iter().any(|held| held.line() == line), claimed);
        if claimed {
            assert!(
                matches!(stepped, Ok(HistoryStep::Selected { .. })),
                "{stepped:?}"
            );
            assert_eq!(tested.pin().unwrap().branch(), line);
        } else {
            assert!(
                matches!(stepped, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
                "{stepped:?}"
            );
            assert_eq!(tested.pin().unwrap().branch(), stood);
        }
    }
}

#[test]
fn a_session_racing_retention_for_a_line_always_stands_on_a_live_branch() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let (main, other) = on_two_branches(&home);
    let stood = main.branch().unwrap();
    for round in 0..200 {
        edit(&main, &format!("main {round}"));
        main.undo(&main.branch_head().unwrap()).unwrap();
        let line = main.lines().unwrap().last().unwrap().line();
        let offer = ahead(&main, line);
        edit(&other, &format!("other {round}"));
        // Steps on and off the line until the prune has been and gone, so
        // it lands between a step's checks and its claim in some rounds.
        thread::scope(|scope| {
            let pruning = scope.spawn(|| other.undo(&other.branch_head().unwrap()).unwrap());
            let mut redoing = false;
            while !pruning.is_finished() {
                if matches!(
                    step(&main, line, redoing.then_some(offer)),
                    Ok(HistoryStep::Selected { .. })
                ) {
                    assert_eq!(main.pin().unwrap().branch(), line, "round {round}");
                    main.branches().switch(stood).unwrap();
                }
                assert_eq!(main.pin().unwrap().branch(), stood, "round {round}");
                redoing = !redoing;
            }
        });
    }
}

#[test]
fn a_line_a_session_stands_on_outlives_every_prune_until_it_leaves() {
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config().delivery(worth_query_open::DeliveryPolicy {
            recent_steps: 1,
            ..Default::default()
        }),
    );
    let (tested, racing) = on_two_branches(&home);
    let main = tested.branch().unwrap();
    edit(&tested, "kept");
    tested.undo(&tested.branch_head().unwrap()).unwrap();
    let line = tested.lines().unwrap()[0].line();
    tested.checkout_history(line).unwrap();
    for round in 0..3 {
        edit(&racing, &format!("round {round}"));
        racing.undo(&racing.branch_head().unwrap()).unwrap();
        assert_eq!(tested.pin().unwrap().branch(), line);
    }
    tested.checkout_history(main).unwrap();
    edit(&racing, "last");
    racing.undo(&racing.branch_head().unwrap()).unwrap();
    assert_eq!(
        tested.checkout_history(line).unwrap(),
        HistoryStep::TruncatedBoundary
    );
    assert_eq!(tested.lines().unwrap().len(), 1);
}
