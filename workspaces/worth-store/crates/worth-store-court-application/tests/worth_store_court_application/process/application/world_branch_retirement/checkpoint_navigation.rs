//! Indexed merge ancestry through actual Directory checkpoint selection.
use super::{create_branch, publish_round};
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::transactions::WorkerIntentBatch;
use worth_runtime_world::facade::{
    PerformedCompositePublication, ProductBranchObservation, RuntimeWorldCancellationSource,
};
use worth_store_testkit_application_oracle::{home_opening, world_home};

#[test]
fn a_cold_directory_merge_reuses_selected_checkpoint_indexes() {
    const ORDINARY_COMMITS: usize = 900;
    let directory = tempfile::tempdir().unwrap();
    let funding = crate::workload::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let fixture = open(directory.path(), &request);
    let bootstrapped = fixture.bootstrap_root(&request);
    let initial = publish(
        &fixture,
        &request,
        bootstrapped.product_branch().clone(),
        crate::batches::create(0),
    );
    let entity = initial
        .component_results()
        .relational_commit_result()
        .unwrap()
        .semantic_result()
        .created_entities()[0]
        .assigned;
    let mut head = initial.consume().take_successor_observation().unwrap();
    let side = create_branch(&fixture, &request, &head, "alternate", true, false);
    let side = publish_round(&fixture, &request, side, 1);
    let source = side.selected_commit().ordinal();
    drop(bootstrapped);
    for revision in 0..ORDINARY_COMMITS {
        head = publish(
            &fixture,
            &request,
            head,
            crate::batches::update(entity, revision),
        )
        .consume()
        .take_successor_observation()
        .unwrap();
    }
    head = publish_round(&fixture, &request, head.merging(side).unwrap(), 2);
    for revision in 3..51 {
        head = publish_round(&fixture, &request, head, revision);
    }
    drop(head);
    super::super::world_occurrence_readmission::close(fixture.home, &request);

    let reopened = open(directory.path(), &request);
    let ports = reopened.home.world();
    let snapshot = ports.inspection_port().history_snapshot().unwrap();
    assert!(snapshot.installed_commits() > ORDINARY_COMMITS);
    assert_eq!(
        snapshot.costs().checkpoint_index_reuses() as usize,
        snapshot.installed_commits()
    );
    let observations = ports.observation_port();
    let head = observations.observe_root_product_branch().unwrap();
    let branches = observations.installed_product_branches(&request).unwrap();
    let alternate = branches
        .branches()
        .iter()
        .find(|entry| entry.branch_identity().name().as_str() == "alternate")
        .unwrap();
    let side = observations
        .observe_product_branch(alternate.branch_identity())
        .unwrap();
    let found = ports
        .branch_port()
        .merge_bases(&request, &head, &side)
        .unwrap();
    assert_eq!(
        found
            .commits()
            .map(|base| base.identity().ordinal())
            .collect::<Vec<_>>(),
        [source]
    );
    assert!(found.visited() <= 60, "visited {}", found.visited());
    drop((found, side, head));
    super::super::world_occurrence_readmission::close(reopened.home, &request);
}

fn open(path: &Path, request: &ExecutionRequest<'_, '_>) -> world_home::WorldHomeFixture {
    let config = home_opening::request(
        path,
        crate::workload::runtime_builder(crate::schema_transition::SOURCE),
    );
    world_home::open_with_retained_history_limit(config, request, 1_100).unwrap()
}

fn publish(
    fixture: &world_home::WorldHomeFixture,
    request: &ExecutionRequest<'_, '_>,
    head: ProductBranchObservation,
    batch: WorkerIntentBatch,
) -> PerformedCompositePublication {
    let cancellation = RuntimeWorldCancellationSource::new();
    let prepared = fixture.prepare_publication(request, head, batch, &cancellation.token());
    fixture.publish(request, prepared, &cancellation.token())
}
