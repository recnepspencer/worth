//! Repeated source values retain the publication selected by each branch.
use super::*;
use worth_query_host::facade::branches::BranchName;

#[test]
fn a_revisited_value_reopens_at_the_selected_publication_with_redo_intact() {
    let directory = worth_harness::tooling::fixture_path::unique_path("revisited-owned-output");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    edit_and_publish(&home, &session, 10);
    edit_and_publish(&home, &session, 12);
    undo_edit(&session);
    edit_and_publish(&home, &session, 12);
    let revisited = session.undo().cursor().unwrap().head;
    edit_and_publish(&home, &session, 14);
    undo_edit(&session);
    assert_eq!(
        session.undo().cursor().unwrap().head.selected_commit(),
        revisited.selected_commit()
    );
    drop(session);
    drop(home);

    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let before = session.undo().cursor().unwrap();
    assert!(before.can_redo);
    assert_eq!(
        RecordedCommitIdentity::from(*before.head.selected_commit()),
        (*revisited.selected_commit()).into()
    );
    assert_eq!(demand_at(&home, &session, INPUT).unwrap(), 0);
    assert_eq!(session.undo().cursor().unwrap(), before);
    assert_items(&session, 12);
    drop(session);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn sibling_branches_reopen_with_their_own_publications_for_equal_values() {
    let directory = worth_harness::tooling::fixture_path::unique_path("sibling-owned-output");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let main = home.local_session(local_principal(), &clock).unwrap();
    edit_and_publish(&home, &main, 10);
    // Both publications consume the same input revision and source footprint.
    main.run(SetInput {
        id: INPUT,
        value: 12,
    })
    .unwrap();
    let branches = main.branches();
    let start = branches.observe(main.branch()).unwrap();
    let name = BranchName::new("feature").unwrap();
    let feature = branches
        .create_branch(main.branch(), &name, start.revision())
        .unwrap();
    let sibling = home
        .local_session(local_principal(), &clock)
        .unwrap()
        .on_branch(feature.branch());
    for session in [&main, &sibling] {
        assert_items(session, 10);
        assert_eq!(demand_at(&home, session, INPUT).unwrap(), 1);
        assert_items(session, 12);
    }
    drop(sibling);
    drop(main);
    drop(home);

    let home = open(&directory, &clock);
    let main = home.local_session(local_principal(), &clock).unwrap();
    let feature = main.branches().branch(&name).unwrap().unwrap();
    let sibling = home
        .local_session(local_principal(), &clock)
        .unwrap()
        .on_branch(feature.branch());
    for session in [&sibling, &main] {
        let before = session.branches().observe(session.branch()).unwrap();
        assert_eq!(demand_at(&home, session, INPUT).unwrap(), 0);
        let after = session.branches().observe(session.branch()).unwrap();
        assert_eq!(after.revision(), before.revision());
        assert_items(session, 12);
    }
    drop(sibling);
    drop(main);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_adopted_gesture_reopens_at_the_last_publication_of_a_revisited_value() {
    let directory = worth_harness::tooling::fixture_path::unique_path("gesture-revisited-output");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    edit_and_publish(&home, &session, 10);
    let owner = session.into_owned();
    let gesture = owner.begin_gesture(LABEL).unwrap();
    for value in [12, 13, 12] {
        gesture.with_session(|fork| edit_and_publish(&home, fork, value));
    }
    let WorkspaceGestureAdoption::AdoptedWithPin { receipt, .. } = gesture
        .adopt_and_pin()
        .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
    else {
        panic!("the adopted revision pins");
    };
    let adopted = RecordedCommitIdentity::from(receipt.commit);
    drop((owner, home));

    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();
    let before = session.undo().cursor().unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*before.head.selected_commit()),
        adopted
    );
    assert_eq!(demand_at(&home, &session, INPUT).unwrap(), 0);
    assert_eq!(session.undo().cursor().unwrap(), before);
    assert_items(&session, 12);
    drop(session);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}
