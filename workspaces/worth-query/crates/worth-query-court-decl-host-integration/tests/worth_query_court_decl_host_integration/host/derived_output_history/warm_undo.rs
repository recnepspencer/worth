//! An edit to a producer-only dependency leaves the demand source unchanged.
use super::*;

use super::schema::ADJUSTMENT;

#[test]
fn undo_restores_output_after_producer_only_edits_in_memory() {
    let clock = WorthQueryAdmissionClock::system();
    let home = DirectoryHome::open_memory(home_config(&clock)).unwrap();
    undo_producer_edits(&home, &clock);
}

#[test]
fn undo_restores_output_after_producer_only_edits_in_directory() {
    let directory = worth_harness::tooling::fixture_path::unique_path("producer-dependency-undo");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let warm = undo_producer_edits(&home, &clock);
    drop(home);

    let home = open(&directory, &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let session = home.local_session(local_principal(), &clock).unwrap();
    assert_eq!(restored_output(&home, &session), warm);
    drop(session);
    drop(home);
    std::fs::remove_dir_all(directory).unwrap();
}

fn undo_producer_edits(
    home: &DirectoryHome,
    clock: &WorthQueryAdmissionClock,
) -> (RecordedCommitIdentity, Vec<(u64, u64)>) {
    let session = home.local_session(local_principal(), clock).unwrap();
    edit_and_publish(home, &session, BASELINE);
    // The target is a Preserve publication by the same producer that will
    // run after each adjustment. It preserves all six owned members.
    edit_and_publish(home, &session, CHANGED);
    let checkpoint = *session.undo().cursor().unwrap().head.selected_commit();

    let mut restored = None;
    for adjustment in [2, 5] {
        session
            .run(SetInput {
                id: ADJUSTMENT,
                value: adjustment,
            })
            .unwrap();
        assert_eq!(demand_at(home, &session, INPUT).unwrap(), 1);
        assert_items(&session, CHANGED + adjustment);

        undo_edit(&session);
        let output = restored_output(home, &session);
        assert_eq!(output.0, checkpoint.into());
        restored = Some(output);
    }
    restored.unwrap()
}

fn restored_output(
    home: &DirectoryHome,
    session: &Session<'_, Program>,
) -> (RecordedCommitIdentity, Vec<(u64, u64)>) {
    let checkpoint = session.undo().cursor().unwrap();
    assert!(checkpoint.can_redo);
    for _ in 0..2 {
        assert_eq!(demand_at(home, session, INPUT).unwrap(), 0);
        assert_eq!(session.undo().cursor().unwrap(), checkpoint);
    }
    let items = items_at(session, INPUT);
    assert_eq!(items, (0..6).map(|key| (key, CHANGED)).collect::<Vec<_>>());
    ((*checkpoint.head.selected_commit()).into(), items)
}
