use super::schema::{BoardSchema, Desktop, Project, ProjectRow, NS};
use super::shared::{ProjectRenamed, ProjectRenamedEffect, SharedProject};
use super::{owner, program, project, rename, PROJECT};
use worth_query_decl::facade::WorthQuery;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationLiveCloseOutcome, WorthQueryApplicationLiveOutcome,
};

#[derive(Clone, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    result = SharedProject, public = true, root = Project, scope = ProjectRow::COL.project_id,
    cardinality = ExactlyOne, limits = 1,
    live = effect(
        ProjectRenamedEffect,
        row_key = SharedProject::id(),
        payload_key = renamed_project,
    ),
)]
pub struct BoardProjectChanges {
    #[worth_query(scope)]
    pub project: String,
}

fn renamed_project(event: &ProjectRenamed) -> String {
    event.project.clone()
}

#[test]
fn effect_stream_cursors_acknowledge_independent_commit_prefixes() {
    let home = program::open_memory();
    let reader = owner(&home);
    let session = home.session(&reader);
    let read = BoardProjectChanges {
        project: PROJECT.to_owned(),
    };
    let mut leading = session.live().subscribe_deltas(read.clone()).unwrap();
    let mut trailing = session.live().subscribe_deltas(read).unwrap();

    rename(&home, "Liftoff");
    let WorthQueryApplicationLiveOutcome::Delivered(first) =
        session.live().next_delta(&mut leading).unwrap()
    else {
        panic!("leading cursor did not deliver the first change");
    };
    assert_eq!(std::slice::from_ref(first.result()), project("Liftoff"));
    let first_basis = leading.acknowledged_resume_basis().unwrap();
    assert_ne!(trailing.acknowledged_resume_basis(), Some(first_basis));

    rename(&home, "Orbit");
    let WorthQueryApplicationLiveOutcome::Delivered(second) =
        session.live().next_delta(&mut leading).unwrap()
    else {
        panic!("leading cursor did not deliver the second change");
    };
    assert_eq!(std::slice::from_ref(second.result()), project("Orbit"));
    let second_basis = leading.acknowledged_resume_basis().unwrap();
    assert!(second_basis.position > first_basis.position);

    let WorthQueryApplicationLiveOutcome::Delivered(repeated) =
        session.live().next_delta(&mut trailing).unwrap()
    else {
        panic!("trailing cursor lost the first unacknowledged change");
    };
    assert_eq!(repeated.result(), first.result());
    assert_eq!(trailing.acknowledged_resume_basis(), Some(first_basis));
    assert_eq!(leading.acknowledged_resume_basis(), Some(second_basis));
    assert!(matches!(
        leading.close(),
        WorthQueryApplicationLiveCloseOutcome::Completed(_)
    ));
    assert!(matches!(
        trailing.close(),
        WorthQueryApplicationLiveCloseOutcome::Completed(_)
    ));
}

#[test]
fn directory_delta_overflow_is_per_reader_and_a_fresh_cursor_opens_after_reopen() {
    use worth_query_host::facade::WorthQueryHomeCloseOptions;
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("directory-delta-overflow-{}", std::process::id()));
    let home = program::open(&path);
    let read = BoardProjectChanges {
        project: PROJECT.to_owned(),
    };
    {
        let session = home.session(owner(&home)).with_live_limits(1, 1);
        let mut leading = session.live().subscribe_deltas(read.clone()).unwrap();
        let mut trailing = session.live().subscribe_deltas(read.clone()).unwrap();
        for label in ["First", "Second"] {
            rename(&home, label);
            let WorthQueryApplicationLiveOutcome::Delivered(update) =
                session.live().next_delta(&mut leading).unwrap()
            else {
                panic!("the leading cursor should receive each committed rename");
            };
            assert_eq!(std::slice::from_ref(update.result()), project(label));
        }
        assert!(matches!(
            session.live().next_delta(&mut trailing).unwrap(),
            WorthQueryApplicationLiveOutcome::Overflow(_)
        ));
        assert!(leading.acknowledged_resume_basis().is_some());
        assert!(matches!(
            leading.close(),
            WorthQueryApplicationLiveCloseOutcome::Completed(_)
        ));
        let _ = trailing.close();
    }
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();

    let reopened = program::open(&path);
    let session = reopened.session(owner(&reopened));
    let mut fresh = session.live().subscribe_deltas(read).unwrap();
    assert!(matches!(
        session.live().next_delta(&mut fresh).unwrap(),
        WorthQueryApplicationLiveOutcome::Pending
    ));
    rename(&reopened, "After restart");
    let WorthQueryApplicationLiveOutcome::Delivered(update) =
        session.live().next_delta(&mut fresh).unwrap()
    else {
        panic!("the reopened Home should deliver new changes");
    };
    assert_eq!(
        std::slice::from_ref(update.result()),
        project("After restart")
    );
    drop(update);
    assert!(matches!(
        fresh.close(),
        WorthQueryApplicationLiveCloseOutcome::Completed(_)
    ));
    reopened
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}
