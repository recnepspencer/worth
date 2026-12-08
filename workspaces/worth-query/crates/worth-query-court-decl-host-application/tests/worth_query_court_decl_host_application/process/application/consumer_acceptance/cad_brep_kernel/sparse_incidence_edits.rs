use super::sparse_incidence_dst::{incidence_budget, update};
use super::{build_high_degree_vertex, import_budget, open_profiled};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::RelationalRuntimeProfile;
use worth_relational::facade::durability::RelationalRegionProbeStatus;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    DeleteRelationIntent, MutationIntent, RecordRef, RelationMutationIntent, WorkerIntentBatch,
};

#[test]
fn cold_cross_region_incidence_edits_publish_under_head_budget() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let profile = RelationalRuntimeProfile::AiWorkflow;
    let main = BranchId("main".into());
    let (vertex, faces, incidences) = {
        let home = open_profiled(directory.path(), import_budget(), profile, true, &execution);
        let model = build_high_degree_vertex(home.home.relational().runtime(), &execution, &main);
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        model
    };
    let open = || {
        open_profiled(
            directory.path(),
            incidence_budget(),
            profile,
            false,
            &execution,
        )
    };
    let reopen = |home: super::super::WorldHome| {
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        open()
    };
    let assert_cold = |runtime: &RelationalRuntime| {
        let region = runtime
            .observe_branch_region_residency(&main, incidences[3].partition_id)
            .expect("the selected branch keeps its relation region");
        assert_eq!(region.head, RelationalRegionProbeStatus::Cold);
        assert_eq!(region.full, RelationalRegionProbeStatus::Cold);
    };
    let home = open();
    let runtime = home.home.relational().runtime();
    assert_cold(runtime);
    let inserted = crate::workload::commit(
        runtime,
        &execution,
        &main,
        crate::batches::relate(faces[5], vertex, 8_000),
    )
    .expect("the cold relation and both endpoint adjacency pages publish");
    let bridge = inserted
        .changed_records
        .iter()
        .find_map(|record| match record {
            RecordRef::Relation(id) => Some(*id),
            _ => None,
        })
        .expect("the committed bridge relation");
    runtime
        .snapshots()
        .release_snapshot(&inserted.snapshot)
        .unwrap();
    assert_cold(runtime);
    let home = reopen(home);
    let runtime = home.home.relational().runtime();
    let updated = crate::workload::commit(runtime, &execution, &main, update(incidences[3], 8_001))
        .expect("the cold relation field and both endpoint revisions publish");
    runtime
        .snapshots()
        .release_snapshot(&updated.snapshot)
        .unwrap();
    assert_cold(runtime);
    let home = reopen(home);
    let runtime = home.home.relational().runtime();
    let delete = WorkerIntentBatch::new("delete incidence").push(MutationIntent::Relation(
        RelationMutationIntent::Delete(DeleteRelationIntent {
            relation_id: bridge,
        }),
    ));
    let removed = crate::workload::commit(runtime, &execution, &main, delete)
        .expect("deleting the cold relation updates both endpoints");
    runtime
        .snapshots()
        .release_snapshot(&removed.snapshot)
        .unwrap();
    assert_cold(runtime);
}
