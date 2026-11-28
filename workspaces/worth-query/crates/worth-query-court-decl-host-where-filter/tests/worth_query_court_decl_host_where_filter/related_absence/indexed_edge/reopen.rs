//! A fresh Directory Home reads the installed index and its persisted relation payload.
use super::*;
use crate::related_absence::{
    schema::Schema,
    world::{app_limits, seed_board, Program, TaskSeed},
};
use worth_execution::{ExecutionRequest, ExecutionResourceLease, LeaseRequest};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::application_program::*;
use worth_query_host::facade::{
    application_contribution::with_bootstrap_advancement_from_request, application_installation::*,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};

fn open(
    directory: std::path::PathBuf,
    execution: ExecutionRequest<'_, '_>,
    tasks: Vec<TaskSeed>,
) -> WorthQueryApplicationHome<Schema, Program> {
    let declaration = Schema::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<Schema, Program>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    let request = WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(directory),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        ((),),
        ApplicationBuildIdentity::parse("68686868-6868-6868-6868-686868686868").unwrap(),
        app_limits(),
        move |_, graph, installed| seed_board(graph, installed, &tasks, &[]),
    );
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .unwrap()
        .unwrap()
}

#[test]
fn relation_field_equality_routes_on_a_reopened_directory() {
    let directory = std::env::temp_dir().join(format!(
        "worth-edge-index-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let tasks = vec![task(1, 1, "open", 1), task(2, 1, "open", 2)];
    let scope = request_scope();
    let lease = ExecutionResourceLease::serial(LeaseRequest {
        policy: ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, None),
        ),
        cancellation: scope.cancellation().execution_token(),
        deadline: scope.deadline(),
    })
    .unwrap();
    let request = ExecutionRequest::leased(&lease);
    let home = open(directory.clone(), request, tasks.clone());
    run_mutate(
        home.runtime(),
        MutateBoard {
            project: 1,
            op: 2,
            task: 1,
            other: 2,
            text: String::new(),
        },
        1,
    );
    home.close(&request).unwrap();

    let home = open(directory.clone(), request, tasks);
    let host = home.runtime();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let result = host
        .runtime()
        .request(&principal, &scope)
        .query(StrengthIntent {
            project: 1,
            strength: 7,
        })
        .execute()
        .unwrap();
    assert_eq!(
        result.rows().iter().map(|row| row.key).collect::<Vec<_>>(),
        [1]
    );
    assert!(result
        .receipt()
        .inspect()
        .observation()
        .and_then(|observation| observation.relation_field_index_generations().next())
        .is_some());
    drop(result);
    home.close(&request).unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}
