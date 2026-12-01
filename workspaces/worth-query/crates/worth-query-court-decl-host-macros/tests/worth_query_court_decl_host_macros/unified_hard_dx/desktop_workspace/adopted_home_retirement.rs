//! A Home retires after adopting gestures, under one law on both media: each
//! fork its workspace head moved to is published, so none holds the close.
use std::path::Path;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

use super::super::courts::temp_home_path;
use super::support::{edit, open, owned, retire, set, task_state};

/// Adopts `states` one gesture at a time, then retires the Home.
fn adopt_and_retire(directory: Option<&Path>, states: &[&str]) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let session = owned(&home, &clock);
    for state in states {
        edit(&session, 1, state);
        assert_eq!(task_state(&session, 1), *state);
    }
    drop(session);
    retire(home);
}

/// Leaves a gesture unadopted beside an adopted head, then retires the Home.
fn adopt_beside_a_cancelled_gesture_and_retire(directory: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(directory, &clock);
    let session = owned(&home, &clock);
    edit(&session, 1, "DONE");
    let abandoned = session.begin_gesture("abandoned").unwrap();
    abandoned.run(set(1, "OPEN")).unwrap();
    abandoned
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("the gesture cancels: {denial:?}"));
    assert_eq!(task_state(&session, 1), "DONE");
    drop(session);
    retire(home);
}

fn reopened_state(path: &Path) -> String {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(path), &clock);
    let session = owned(&home, &clock);
    let state = task_state(&session, 1);
    drop(session);
    retire(home);
    state
}

#[test]
fn a_memory_home_retires_after_one_adoption_and_after_several() {
    adopt_and_retire(None, &["DONE"]);
    adopt_and_retire(None, &["DONE", "OPEN", "DONE"]);
}

#[test]
fn a_directory_home_retires_after_one_adoption_and_after_several() {
    for states in [&["DONE"][..], &["DONE", "OPEN", "DONE"]] {
        let path = temp_home_path("adopted-retirement");
        adopt_and_retire(Some(&path), states);
        assert_eq!(reopened_state(&path), "DONE");
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn memory_and_directory_homes_retire_beside_a_cancelled_gesture() {
    adopt_beside_a_cancelled_gesture_and_retire(None);
    let path = temp_home_path("cancelled-gesture-retirement");
    adopt_beside_a_cancelled_gesture_and_retire(Some(&path));
    assert_eq!(reopened_state(&path), "DONE");
    std::fs::remove_dir_all(path).unwrap();
}
