//! Read and extend an owned output after its publishing gesture fork closes.
use super::*;
use worth_query_host::facade::{
    branches::BranchName, undo::UndoHeadToken, workspace::WorkspaceHeadReceipt,
};

const NAMED: &str = "input-experiment";

#[test]
fn accepting_a_named_gesture_keeps_its_output_demandable() {
    let clock = WorthQueryAdmissionClock::system();
    let home = DirectoryHome::open_memory(home_config(&clock)).unwrap();
    let receipt = adopt_changed_output(&home, &clock);
    let main = home.local_session(local_principal(), &clock).unwrap();
    let named = main.clone().on_branch(receipt.branch);

    assert_retained(&home, &named, CHANGED);
    assert_retained(&home, &main, BASELINE);
}

#[test]
fn an_edit_at_the_accepted_named_head_can_use_the_adopted_output() {
    let clock = WorthQueryAdmissionClock::system();
    let home = DirectoryHome::open_memory(home_config(&clock)).unwrap();
    let receipt = adopt_changed_output(&home, &clock);
    let named = home
        .local_session(local_principal(), &clock)
        .unwrap()
        .on_branch(receipt.branch);

    // The edit is the first reader on the adopted reference.
    edit_using_adopted_output(&home, &named, receipt.head_token());
}

#[test]
fn a_reopened_named_gesture_keeps_its_outputs_through_undo_and_redo() {
    let directory = worth_harness::tooling::fixture_path::unique_path("named-gesture-output");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let adopted = RecordedCommitIdentity::from(adopt_changed_output(&home, &clock).commit);
    drop(home);

    let home = open(&directory, &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let main = home.local_session(local_principal(), &clock).unwrap();
    let branch = main
        .branches()
        .branch(&BranchName::new(NAMED).unwrap())
        .unwrap()
        .unwrap();
    let named = main.clone().on_branch(branch.branch());
    let serving = main.undo().cursor().unwrap();
    let accepted = named.undo().cursor().unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*accepted.head.selected_commit()),
        adopted
    );
    assert_eq!(accepted.next_undo_label.as_deref(), Some(LABEL));
    assert_retained(&home, &named, CHANGED);

    let undone = named.undo().undo(accepted.head).unwrap();
    assert!(undone.cursor.can_redo);
    assert_retained(&home, &named, BASELINE);
    let redone = named.undo().redo(undone.current_head).unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*redone.current_head.selected_commit()),
        adopted
    );
    assert_retained(&home, &named, CHANGED);
    assert_retained(&home, &main, BASELINE);
    assert_eq!(main.undo().cursor().unwrap(), serving);
    edit_using_adopted_output(&home, &named, redone.current_head);

    drop((named, main));
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}

fn adopt_changed_output(
    home: &DirectoryHome,
    clock: &WorthQueryAdmissionClock,
) -> WorkspaceHeadReceipt {
    let main = home.local_session(local_principal(), clock).unwrap();
    edit_and_publish(home, &main, BASELINE);
    let branch = main
        .branches()
        .create_branch(
            main.branch(),
            &BranchName::new(NAMED).unwrap(),
            main.branches().observe(main.branch()).unwrap().revision(),
        )
        .unwrap();
    let named = main.on_branch(branch.branch()).into_owned();
    let gesture = named.begin_gesture(LABEL).unwrap();
    gesture.with_session(|fork| edit_and_publish(home, fork, CHANGED));
    gesture.adopt().map_err(|(_, denial)| denial).unwrap()
}

fn assert_retained(home: &DirectoryHome, session: &Session<'_, Program>, value: u64) {
    let head = session.undo().cursor().unwrap();
    assert_eq!(
        demand_at(home, session, INPUT).expect("demand the retained set"),
        0
    );
    assert_eq!(session.undo().cursor().unwrap(), head);
    assert_items(session, value);
}

fn edit_using_adopted_output(
    home: &DirectoryHome,
    named: &Session<'_, Program>,
    head: UndoHeadToken,
) {
    named
        .run_with_key_at_head(
            reader::ObserveSet {
                id: INPUT,
                expected: CHANGED,
            },
            &u64::MAX,
            head.expected_head(),
        )
        .expect("the follow-up edit reads the adopted set");
    demand(home, named).expect("publish the updated set");
    assert_items(named, CHANGED + 1);
}
