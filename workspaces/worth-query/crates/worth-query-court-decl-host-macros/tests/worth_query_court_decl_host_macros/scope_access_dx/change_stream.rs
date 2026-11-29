use super::schema::{BoardSchema, Desktop, Project, ProjectId, NS};
use super::shared::{ProjectRenamed, ProjectRenamedEffect, SharedProject};
use super::{owner, program, project, rename, PROJECT};
use worth_query_decl::facade::WorthQuery;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationLiveCloseOutcome, WorthQueryApplicationLiveOutcome,
};

#[derive(Clone, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    result = SharedProject, root = Project, scope = ProjectId,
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
    let mut leading = session.subscribe_changes(read.clone()).unwrap();
    let mut trailing = session.subscribe_changes(read).unwrap();

    rename(&home, "Liftoff");
    let WorthQueryApplicationLiveOutcome::Delivered(first) =
        session.next_change(&mut leading).unwrap()
    else {
        panic!("leading cursor did not deliver the first change");
    };
    assert_eq!(std::slice::from_ref(first.result()), project("Liftoff"));
    let first_basis = leading.acknowledged_resume_basis().unwrap();
    assert_ne!(trailing.acknowledged_resume_basis(), Some(first_basis));

    rename(&home, "Orbit");
    let WorthQueryApplicationLiveOutcome::Delivered(second) =
        session.next_change(&mut leading).unwrap()
    else {
        panic!("leading cursor did not deliver the second change");
    };
    assert_eq!(std::slice::from_ref(second.result()), project("Orbit"));
    let second_basis = leading.acknowledged_resume_basis().unwrap();
    assert!(second_basis.position > first_basis.position);

    let WorthQueryApplicationLiveOutcome::Delivered(repeated) =
        session.next_change(&mut trailing).unwrap()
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
