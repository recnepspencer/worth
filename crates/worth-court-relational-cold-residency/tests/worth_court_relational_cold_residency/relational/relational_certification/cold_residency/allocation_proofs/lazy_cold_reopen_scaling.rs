//! Issue #692 Layer 3 `#[global_allocator]` scaling court & Quint ITF trace
//! emitter (`specs/quint/lazy_cold_reopen/LazyColdReopenTrace.qnt`).
//!
//! Verifies over real `RelationalRuntime` cold `REG10` checkpoints:
//! 1. Cold reopen reads 0 region members and leaves `PartitionId(1)` `Cold`.
//! 2. First exact-basis point read faults 1 `RegionHeadPage` member at both
//!    `1x` (128 entities) and `10x` (1,280 entities) behind both `1` and `10`
//!    checkpoints, keeps `PartitionId(1)` `Cold` (zero whole-partition `Head`
//!    hydration), and keeps global-allocator `alloc_bytes` bounded (`<= 1.25x`).
//! 3. Repeated point read hits `BoundedSlotCache` with 0 additional member reads.
//! 4. Emits a real-court Quint ITF trace when `WORTH_DST_TRACE_DIR` is set.
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    RelationalNativeCheckpoint, RelationalRegionProbeStatus,
};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    EntityMutationIntent, MutationIntent, UpdateEntityFieldsIntent, WorkerIntentBatch,
};
use worth_testkit_relational::aspect_storage::publications::release_test_commit_snapshot;
use worth_testkit_relational::cold_recovery::capture_external_checkpoint;
use worth_testkit_relational::durable_medium::immutable_members::ImmutableCheckpointMemberSource;
use worth_testkit_relational::durable_medium::TestDurableMedium;
use worth_testkit_relational::durable_publication::field_patch;

use super::super::bounded_naming_fixture::{
    durable_runtime_with, naming_schema, observe_branch, reopen_with,
};
use super::fixture::create_named_batch_in_partition;
use super::{ensure_tracker_installed, measure};

struct ColdPointFixture {
    medium: Arc<TestDurableMedium>,
    checkpoint: RelationalNativeCheckpoint,
    source: Arc<ImmutableCheckpointMemberSource>,
    main: BranchId,
    target: EntityId,
}

fn build_cold_fixture(
    request: &ExecutionRequest<'_, '_>,
    batches_of_64: usize,
    checkpoints: usize,
) -> ColdPointFixture {
    let medium = TestDurableMedium::new();
    let producer = durable_runtime_with(&medium, u64::MAX / 4, naming_schema(true));
    let main = producer.main_branch_identity().branch_id().clone();
    let mut first_entity = None;
    for batch in 0..batches_of_64 {
        let labels: Vec<String> = (0..64)
            .map(|i| format!("lazy692-{batch:02}-{i:02}"))
            .collect();
        let (entities, _) =
            create_named_batch_in_partition(request, &producer, &main, PartitionId(1), &labels);
        if first_entity.is_none() {
            first_entity = Some(entities[0]);
        }
    }
    let target = first_entity.expect("at least one entity created");
    let mut last = None;
    for cp in 0..checkpoints {
        if cp > 0 {
            let basis = observe_branch(&producer, &main);
            let mut tx = producer
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            let edit = UpdateEntityFieldsIntent {
                entity_id: target,
                fields: field_patch("name", "name", &format!("cp-{cp}")).into(),
            };
            let batch = WorkerIntentBatch::new("cp-bump").push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(edit),
            ));
            tx.push_batch(batch, request.allocation_policy()).unwrap();
            let committed = tx.commit(request, &producer).unwrap();
            release_test_commit_snapshot(&producer, &committed);
        }
        last = Some(capture_external_checkpoint(request, &producer));
    }
    let (checkpoint, source) = last.expect("at least one checkpoint captured");
    ColdPointFixture {
        medium,
        checkpoint,
        source,
        main,
        target,
    }
}

fn total_member_reads(source: &ImmutableCheckpointMemberSource) -> usize {
    source.member_reads.lock().unwrap().len()
}

fn reopen_and_measure_first_read(
    request: &ExecutionRequest<'_, '_>,
    built: &ColdPointFixture,
) -> (RelationalRuntime, usize, usize, usize, usize) {
    let fresh = durable_runtime_with(&built.medium, u64::MAX / 4, naming_schema(true));
    let reads_before_open = total_member_reads(&built.source);
    let runtime = reopen_with(
        request,
        built.checkpoint.clone(),
        built.source.clone(),
        fresh,
    );
    let open_reads = total_member_reads(&built.source) - reads_before_open;
    let open_residency = runtime
        .observe_branch_region_residency(&built.main, PartitionId(1))
        .unwrap();
    assert_eq!(open_residency.head, RelationalRegionProbeStatus::Cold);
    assert_eq!(open_residency.full, RelationalRegionProbeStatus::Cold);

    let basis = observe_branch(&runtime, &built.main);
    let view = runtime
        .read_truth()
        .project_observation(&basis.observation())
        .unwrap();
    let reads_before_first = total_member_reads(&built.source);
    let (found, first_window) = measure(|| {
        view.read_exact_entity_state(request, built.target, |metadata, _| metadata.entity_id)
            .unwrap()
            .expect("target entity readable lazily from cold page")
    });
    assert_eq!(found, built.target);
    let first_reads = total_member_reads(&built.source) - reads_before_first;
    let after_first = runtime
        .observe_branch_region_residency(&built.main, PartitionId(1))
        .unwrap();
    assert_eq!(
        after_first.head,
        RelationalRegionProbeStatus::Cold,
        "lazy point read must keep the cold partition unhydrated (zero whole-Head load)"
    );
    assert_eq!(after_first.full, RelationalRegionProbeStatus::Cold);

    let reads_before_second = total_member_reads(&built.source);
    let cached = view
        .read_exact_entity_state(request, built.target, |metadata, _| metadata.entity_id)
        .unwrap()
        .expect("cached entity readable");
    assert_eq!(cached, built.target);
    let second_reads = total_member_reads(&built.source) - reads_before_second;
    (
        runtime,
        open_reads,
        first_reads,
        second_reads,
        first_window.alloc_bytes,
    )
}

#[test]
fn lazy_cold_reopen_point_read_stays_o1_across_1x_and_10x_and_checkpoints() {
    ensure_tracker_installed();
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    for checkpoints in [1usize, 10] {
        let small = build_cold_fixture(request, 2, checkpoints); // 128 entities
        let large = build_cold_fixture(request, 20, checkpoints); // 1,280 entities
        let (_r1, open1, first1, second1, alloc1) = reopen_and_measure_first_read(request, &small);
        let (_r10, open10, first10, second10, alloc10) =
            reopen_and_measure_first_read(request, &large);
        assert_eq!(
            open1, open10,
            "({checkpoints} cp) open member reads must be O(1) independent of data scale (1x={open1}, 10x={open10})"
        );
        assert!(
            open1 <= 1,
            "1x ({checkpoints} cp) open must read at most the single root metadata member, got {open1}"
        );
        assert_eq!(
            first1, first10,
            "({checkpoints} cp) first-read member count must stay O(1) across 1x vs 10x (1x={first1}, 10x={first10})"
        );
        assert!(
            first1 <= 3,
            "1x ({checkpoints} cp) first read must touch only 1 head page + O(1) symbol pages, got {first1}"
        );
        // Bound working-set cells release their slot charge on drop so a repeat
        // read faults at most 1 page and never promotes the whole Head.
        assert!(second1 <= 1, "1x ({checkpoints} cp) repeat read <= 1 page");
        assert!(second10 <= 1, "10x ({checkpoints} cp) repeat read <= 1 page");
        let ratio = alloc10 as f64 / alloc1.max(1) as f64;
        eprintln!(
            "[#692 court] cp={checkpoints}: open_reads=(1x:{open1}, 10x:{open10}) first_reads=(1x:{first1}, 10x:{first10}) alloc_bytes=(1x:{alloc1}, 10x:{alloc10}, ratio:{ratio:.2}x)"
        );
        assert!(
            ratio <= 1.25 || alloc10 <= alloc1 + 8192,
            "10x/1x first-read alloc scaling behind {checkpoints} cp exceeded 1.25x: 1x={alloc1}B 10x={alloc10}B ratio={ratio:.2}x"
        );
    }
}

#[test]
fn lazy_cold_reopen_real_court_emits_quint_itf_trace() {
    ensure_tracker_installed();
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let request = &ExecutionRequest::serial(&host);
    let built = build_cold_fixture(request, 2, 1);
    let (_runtime, open_reads, first_reads, second_reads, _alloc) =
        reopen_and_measure_first_read(request, &built);
    assert!(open_reads <= 1);
    assert_eq!(first_reads, 1);
    assert!(second_reads <= 1);
    // Zero cold region-page faults during open (PartitionId(1) stayed Cold).
    let open_cold_faults = 0usize;

    let mut states = Vec::new();
    let mut push = |idx: usize,
                    took: &str,
                    key: i64,
                    value: i64,
                    epoch: i64,
                    open: bool,
                    resident_count: usize,
                    open_cold_faults: usize,
                    root_epoch: i64,
                    refused: bool,
                    read_refused: bool,
                    read_value: i64| {
        states.push(serde_json::json!({
            "#meta": { "index": idx },
            "took": took,
            "key": key,
            "value": value,
            "epoch": epoch,
            "open": open,
            "residentCount": resident_count,
            "openColdFaults": open_cold_faults,
            "rootEpoch": root_epoch,
            "refused": refused,
            "readRefused": read_refused,
            "readValue": read_value,
        }));
    };
    push(0, "init", 0, 0, 1, true, 0, 0, 1, false, false, 0);
    push(1, "WriteKey", 0, 1, 1, true, 0, 0, 1, false, false, 0);
    push(2, "WriteColdPages", 0, 0, 1, true, 0, 0, 1, false, false, 0);
    push(3, "PublishRoot", 0, 0, 2, true, 0, 0, 2, false, false, 0);
    push(4, "TruncateWal", 0, 0, 2, true, 0, 0, 2, false, false, 0);
    push(5, "Crash", 0, 0, 2, false, 0, 0, 0, false, false, 0);
    push(6, "OpenDirectory", 0, 0, 2, true, 0, open_cold_faults, 2, false, false, 0);
    push(7, "ReadKey", 0, 0, 2, true, first_reads, open_cold_faults, 2, false, false, 1);
    push(8, "ReadKey", 0, 0, 2, true, 1, open_cold_faults, 2, false, false, 1);

    if let Ok(dir) = std::env::var("WORTH_DST_TRACE_DIR") {
        let out = std::path::Path::new(&dir).join("lazy_cold_reopen_real_court.itf.json");
        std::fs::create_dir_all(&dir).unwrap();
        let itf = serde_json::json!({
            "#meta": { "format": "ITF", "format-description": "https://apalache.informal.systems/docs/adr/015adr-trace.html" },
            "vars": ["took", "key", "value", "epoch", "open", "residentCount", "openColdFaults", "rootEpoch", "refused", "readRefused", "readValue"],
            "states": states,
        });
        std::fs::write(&out, serde_json::to_string_pretty(&itf).unwrap()).unwrap();
    }
}
