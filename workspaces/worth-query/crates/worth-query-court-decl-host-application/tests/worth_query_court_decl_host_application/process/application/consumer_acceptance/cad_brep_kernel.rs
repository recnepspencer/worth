//! WORTH CAD (high-fanout B-rep kernel): one oversized placement group with a
//! high-degree vertex whose adjacency spills across continuation pages beyond the
//! resident allowance, producer-verified cold kind/adjacency summaries, and a
//! local feature edit whose cold reads do not grow with its placement group. Large tessellation and
//! STEP blobs stream through `ValueReader` on `worth_relational::facade::storage`;
//! that release-graph court lives outside the workspaces, in
//! `docs/dx-reference/store_m4_spike/tests/large_value_streaming_heap_bound.rs`.
use super::{commit, create_record, member_reads, open_profiled};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId, PartitionId, RelationId};
use worth_relational::facade::transactions::WorkerIntentBatch;

mod local_edit_commitment_parity;
mod local_edit_lifecycle;
mod single_group_point_reads;
mod sparse_incidence_dst;
mod sparse_incidence_edits;

const VERTEX_PARTITION: u32 = 3;
const FACE_PARTITION: u32 = 4;
const VERTEX_DEGREE: usize = 768;
const ADJACENCY_ALLOWANCE: u64 = 16 * 1024;
const RELATION_KIND: KindId = KindId(2);

/// The model is imported by a batch tool with ample memory.
fn import_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 32 * 1024 * 1024,
        historical_working_set_bytes: 32 * 1024 * 1024,
        max_in_flight_fill_bytes: 32 * 1024 * 1024,
        streaming_window_bytes: 32 * 1024,
    }
}

/// The editing kernel runs under a tight head working set: a local edit
/// reads and reseals only the head pages it touches (Store M4.8b).
fn kernel_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 128 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 32 * 1024,
    }
}

/// One B-rep vertex incident to `VERTEX_DEGREE` faces, all faces in one placement group.
fn build_high_degree_vertex(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    main: &BranchId,
) -> (EntityId, Vec<EntityId>, Vec<RelationId>) {
    let vertex = commit(
        runtime,
        execution,
        main,
        create_record(1, VERTEX_PARTITION, 0),
    )
    .entities()[0];
    let mut faces = Vec::with_capacity(VERTEX_DEGREE);
    for group in 0..4 {
        let mut batch = WorkerIntentBatch::new(format!("cad-faces-{group}"));
        for face in 0..VERTEX_DEGREE / 4 {
            let step = 10 + group * VERTEX_DEGREE + face;
            batch
                .intents
                .extend(create_record(step, FACE_PARTITION, 0).intents);
        }
        faces.extend(commit(runtime, execution, main, batch).entities());
    }
    let mut incidences = Vec::with_capacity(VERTEX_DEGREE);
    for group in 0..4 {
        let mut batch = WorkerIntentBatch::new(format!("cad-incidence-{group}"));
        for face in &faces[group * VERTEX_DEGREE / 4..(group + 1) * VERTEX_DEGREE / 4] {
            batch
                .intents
                .extend(crate::batches::relate(vertex, *face, 5_000).intents);
        }
        incidences.extend(
            commit(runtime, execution, main, batch)
                .records
                .iter()
                .filter_map(|record| match record {
                    worth_relational::facade::transactions::RecordRef::Relation(r) => Some(*r),
                    worth_relational::facade::transactions::RecordRef::Entity(_) => None,
                }),
        );
    }
    incidences.sort_unstable();
    (vertex, faces, incidences)
}

#[test]
fn cad_high_degree_vertex_pages_adjacency_and_feature_edit_faults_constant_cold_members() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("cad");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let (vertex, faces, incidences, features) = {
        let home = open_profiled(
            &location,
            import_budget(),
            RelationalRuntimeProfile::AiWorkflow,
            true,
            &execution,
        );
        let runtime = home.home.relational().runtime();
        let model = build_high_degree_vertex(runtime, &execution, &main);
        // Unrelated features elsewhere in the model, each its own placement group.
        let mut features = Vec::new();
        for partition in 5..=8 {
            features.extend(
                commit(
                    runtime,
                    &execution,
                    &main,
                    create_record(9_000 + partition as usize, partition, 2048),
                )
                .entities(),
            );
        }
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        (model.0, model.1, model.2, features)
    };

    let home = open_profiled(
        &location,
        kernel_budget(),
        RelationalRuntimeProfile::AiWorkflow,
        false,
        &execution,
    );
    let runtime = home.home.relational().runtime();
    // The vertex's adjacency exceeds the allowance and is paged, never resident whole.
    let (mut traversed, pages, decoded, peak, evictions, was_resident) = runtime
        .certification_scan_hub_adjacency_continuation(
            &main,
            vertex,
            RELATION_KIND,
            ADJACENCY_ALLOWANCE,
        );
    traversed.sort_unstable();
    assert_eq!(
        traversed, incidences,
        "every incident face is traversed exactly once"
    );
    assert!(
        !was_resident,
        "the vertex placement group stays cold during traversal"
    );
    assert!(
        pages > 1 && decoded > ADJACENCY_ALLOWANCE,
        "adjacency spans continuation pages"
    );
    assert!(
        peak <= ADJACENCY_ALLOWANCE && evictions > 0,
        "paging stays inside the allowance"
    );

    // Producer-written summaries prune cold scans to the same hits and reject forgeries.
    let (pruned_hits, canonical_hits, forged_summary_rejected) = runtime
        .certification_verify_cold_adjacency_summary(
            &main,
            PartitionId(VERTEX_PARTITION),
            RELATION_KIND,
        );
    assert_eq!(
        pruned_hits, canonical_hits,
        "summary pruning never drops a hit"
    );
    assert!(
        forged_summary_rejected,
        "cold verification rejects an unauthenticated summary"
    );

    // Editing one face of the large group faults no more cold members than editing
    // a feature in a one-record group, and touches no other placement group.
    // (Here the whole group fits and warms; under a tight head working set an
    // edit reseals only its head page instead: Store M4.8b, `local_edit_lifecycle`.)
    let small_before = member_reads(&home);
    commit(
        runtime,
        &execution,
        &main,
        crate::batches::update(features[0], 76),
    );
    let small_edit = member_reads(&home) - small_before;
    let large_before = member_reads(&home);
    commit(
        runtime,
        &execution,
        &main,
        crate::batches::update(faces[0], 77),
    );
    let large_edit = member_reads(&home) - large_before;
    assert!(
        large_edit <= small_edit + 2,
        "a face edit in a {VERTEX_DEGREE}-face group must fault O(touched) members: large={large_edit} small={small_edit}"
    );
    crate::durable_run::world::close(home, &execution);
}
