//! Dependent publications keep exact prior correspondence across reopen and navigation.
use super::*;

pub(super) const UPSTREAM: u64 = 2;
pub(super) const FIRST_VALUE: u64 = 31;
pub(super) const SECOND_VALUE: u64 = 32;

#[test]
fn a_dependent_output_can_be_demanded_after_cold_undo_then_redo() {
    dependent_history(true);
}

#[test]
fn a_dependent_output_can_be_demanded_after_cold_redo_then_undo() {
    dependent_history(false);
}

fn dependent_history(reopen_undone: bool) {
    let directory = worth_harness::tooling::fixture_path::unique_path("dependent-output-history");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    session
        .run(SetInput {
            id: UPSTREAM,
            value: BASELINE,
        })
        .unwrap();
    demand_at(&home, &session, UPSTREAM).unwrap();
    assert_items_at(&session, UPSTREAM, BASELINE);
    edit_and_publish(&home, &session, BASELINE);
    edit_and_publish(&home, &session, FIRST_VALUE);
    edit_and_publish(&home, &session, SECOND_VALUE);
    if reopen_undone {
        undo_edit(&session);
    }
    drop(session);
    drop(home);

    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let selected = session.undo().cursor().unwrap();
    assert_items(
        &session,
        if reopen_undone {
            FIRST_VALUE
        } else {
            SECOND_VALUE
        },
    );
    assert_eq!(
        demand_at(&home, &session, INPUT).expect("demand at the reopened head"),
        1
    );
    assert_eq!(session.undo().cursor().unwrap(), selected);
    if reopen_undone {
        let undo = session.undo();
        let edit = undo.redo(selected.head).unwrap();
        undo.redo(edit.current_head).unwrap();
    } else {
        undo_edit(&session);
    }
    let navigated = session.undo().cursor().unwrap();
    assert_items(
        &session,
        if reopen_undone {
            SECOND_VALUE
        } else {
            FIRST_VALUE
        },
    );
    assert_eq!(
        demand_at(&home, &session, INPUT).expect("demand at the navigated head"),
        1
    );
    assert_eq!(session.undo().cursor().unwrap(), navigated);
    drop(session);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}
