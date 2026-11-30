//! Directory readmission retires durable orphans and preserves the serving branch.
use std::path::PathBuf;

use worth_query_decl::facade::{
    application_program::ApplicationProgramAuthoring, application_schema::ApplicationSchema,
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_contribution::with_bootstrap_advancement,
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    historical_cursor::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest},
    product::WorthQueryWorkspaceBranchName,
    workspace::WorkspaceHeadReceipt,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
    WorthQueryHomeRetirement, DEFAULT_HOST_EXECUTION_POLICY,
};

use super::super::courts::{build_id, temp_home_path};
use super::super::program::{owner, DaymarkHome, DaymarkProgram, DaymarkRuntime};
use super::super::schema::DaymarkSchema;
use super::support::{config, edit, set, task_state};

#[test]
fn directory_reopen_in_advancement_retires_orphan_and_preserves_serving_gesture() {
    let path = temp_home_path("workspace-orphan-recovery");
    let clock = WorthQueryAdmissionClock::system();
    let home: DaymarkHome =
        WorthQueryApplicationHome::open_directory(&path, config(&clock)).unwrap();
    let session = home.session(owner(&home, &clock)).into_owned();
    let adopted_first = edit(&session, 1, "DONE");

    let caller = home.session(owner(&home, &clock));
    let workspace = caller.workspace();
    let orphan = workspace.begin_gesture("unfinished").unwrap();
    let orphan_edit = orphan
        .select_workspace_target()
        .run(set(3, "DONE"))
        .unwrap();
    let publication = orphan_edit.receipt().committed_product_publication();
    let orphan_name = publication.product_branch().name().as_str().to_owned();
    let orphan_commit = publication.composite_commit().ordinal();
    assert!(WorthQueryWorkspaceBranchName::parse(&orphan_name).is_some());

    let funding = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let request = ExecutionRequest::serial(&funding);
    {
        let observed = home
            .branches()
            .observe_installed_product_branches(&request)
            .unwrap();
        let live = observed
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == orphan_name)
            .expect("the gesture joined the Directory branch inventory");
        let recorded = live
            .durable_product_reference()
            .unwrap()
            .expect("the exact Directory fork commit has a durable ProductRef");
        assert_eq!(recorded.selected_commit().ordinal(), orphan_commit);
        assert_eq!(
            workspace.unsettled_gestures().unwrap(),
            [orphan_edit.receipt().product_branch()]
        );
    }

    drop(orphan.complete());
    drop(orphan_edit);
    drop(caller);
    let adopted_second = edit(&session, 2, "DONE");

    // Model process loss after the Directory acknowledged both adoptions and the orphan edit.
    drop(session);
    drop(home);
    let expected_name = orphan_name.as_bytes();
    assert!(
        std::fs::read_dir(path.join("families").join("wal"))
            .expect("the fresh Directory Home has a durable journal")
            .map(|entry| entry.unwrap().path())
            .filter(|segment| segment.extension().is_some_and(|ext| ext == "wal"))
            .any(|segment| std::fs::read(segment)
                .unwrap()
                .windows(expected_name.len())
                .any(|bytes| bytes == expected_name)),
        "the acknowledged orphan's exact World branch name was on disk before reopen"
    );

    let assert_recovered = |home: &DaymarkHome| {
        assert_gesture_recovery(
            home,
            &clock,
            &request,
            &orphan_name,
            &adopted_first,
            &adopted_second,
        );
    };
    let home = reopen_in_advancement(path.clone(), &clock);
    assert_recovered(&home);
    home.checkpoint(&request)
        .expect("checkpoint the recovered workspace after orphan retirement");
    drop(home);

    let home = reopen_in_advancement(path.clone(), &clock);
    assert_recovered(&home);
    assert!(
        WorthQueryHomeRetirement::new(home)
            .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
            .is_ok(),
        "the checkpoint-reopened Home retires"
    );
    std::fs::remove_dir_all(path).unwrap();
}

fn assert_gesture_recovery(
    home: &DaymarkHome,
    clock: &WorthQueryAdmissionClock,
    request: &ExecutionRequest<'_, '_>,
    orphan_name: &str,
    adopted_first: &WorkspaceHeadReceipt,
    adopted_second: &WorkspaceHeadReceipt,
) {
    let session = home.session(owner(home, clock)).into_owned();
    let installed = home.branches().installed_product_branches(request).unwrap();
    assert!(installed
        .branches()
        .iter()
        .all(|branch| { branch.branch_identity().name().as_str() != orphan_name }));
    assert!(
        installed.branches().iter().all(|branch| {
            branch.lifecycle_incarnation().ordinal() != adopted_first.branch.occurrence_ordinal()
        }),
        "the superseded gesture stays retired after reopen"
    );
    assert!(
        installed.branches().iter().any(|branch| {
            branch.lifecycle_incarnation().ordinal() == adopted_second.branch.occurrence_ordinal()
                && branch.selected_commit().ordinal() == adopted_second.commit.ordinal()
                && branch.served_as_root()
        }),
        "the serving gesture survives reopen"
    );
    assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
    assert_eq!(task_state(&session, 1), "DONE");
    assert_eq!(task_state(&session, 2), "DONE");
    assert_eq!(task_state(&session, 3), "OPEN");
}

fn reopen_in_advancement(path: PathBuf, clock: &WorthQueryAdmissionClock) -> DaymarkHome {
    let declaration = DaymarkSchema::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<DaymarkSchema, DaymarkProgram>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    let limits = WorthQueryApplicationLimits::bounded_serial(clock.clone())
        .with_execution_policy(DEFAULT_HOST_EXECUTION_POLICY)
        .install()
        .unwrap();
    let opening = WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(path),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        (DaymarkRuntime::new(),),
        build_id(),
        limits,
        |_, _, _| unreachable!("reopen must not initialize a Directory"),
    );
    with_bootstrap_advancement(DEFAULT_HOST_EXECUTION_POLICY, |phase| {
        opening.open_in_advancement(&phase)
    })
    .expect("bootstrap advancement opens")
    .unwrap_or_else(|refused| panic!("reopen refused: {}", refused.phase().detail()))
}
