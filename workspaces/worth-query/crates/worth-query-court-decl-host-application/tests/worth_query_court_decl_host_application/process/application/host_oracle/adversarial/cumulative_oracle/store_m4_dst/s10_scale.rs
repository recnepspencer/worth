//! Scenario S10: Four genuinely independent `1x / 10x` scaling axes under the
//! EXACT SAME enforced `ResidencyBudget`:
//! 1. DB size (`>= 10.0x` disk bytes, other 3 axes fixed),
//! 2. Record cardinality (`20` vs `200`, DB size held near `1x`, commits/res fixed),
//! 3. Persisted `CHK24` pending reservations across reopen (`4` vs `40`),
//! 4. Retained commit history true `10x` (`10` vs `100` commits).
use super::{phys_ops, verus_mutants, BackendKind};
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::transactions::{
    CreateIntent, MutationIntent, RecordRef, WorkerIntentBatch,
};
use worth_runtime_world::facade::{NestedDropPolicy, PinScope, PinSpec, RuntimeWorldRetentionPort};

fn constant_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 512 * 1024,
        historical_working_set_bytes: 256 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

fn open_budgeted_world(
    loc: &Path,
    init_world: bool,
    exec: &ExecutionRequest<'_, '_>,
) -> world_home::WorldHomeFixture {
    let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .residency_budget(constant_budget());
    let fx = world_home::open(home_opening::request(loc, builder), exec).unwrap();
    if init_world {
        drop(fx.bootstrap_root(exec));
    }
    fx
}

fn create_padded(step: usize, partition: u32, payload_bytes: usize) -> WorkerIntentBatch {
    let mut batch = crate::batches::create(step);
    let MutationIntent::Create(CreateIntent::Entity(spec)) = &mut batch.intents[0] else {
        panic!("entity create");
    };
    spec.partition_id = PartitionId(partition);
    let value = format!("s10-p{partition}-{step}-{}", "d".repeat(payload_bytes));
    spec.fields = crate::batches::field_patch("name", &value);
    batch
}

struct AxisParams {
    records_total: usize,
    payload_bytes: usize,
    extra_update_commits: usize,
    outstanding_reservations: usize,
}

impl AxisParams {
    fn new(
        records_total: usize,
        payload_bytes: usize,
        extra_update_commits: usize,
        outstanding_reservations: usize,
    ) -> Self {
        Self {
            records_total,
            payload_bytes,
            extra_update_commits,
            outstanding_reservations,
        }
    }
}

#[derive(Debug)]
struct AxisMetrics {
    disk_bytes: u64,
    live_entities: usize,
    commit_count: usize,
    observed_post_reopen_reservations: usize,
    reopen_members: u64,
    reopen_commits: u64,
    fork_members: u64,
    fork_disk_delta: u64,
    edit_members: u64,
    cutover_inspected: u64,
    cutover_routes: u64,
}

fn measure_independent_axis(params: AxisParams) -> AxisMetrics {
    let dir = tempfile::tempdir().unwrap();
    let loc = dir.path().join("home");
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let partitions = 4u32;
    let mut first_entity = None;
    let (disk_bytes, live_entities, commit_count);
    {
        let fx = open_budgeted_world(&loc, true, &exec);
        let rt = fx.home.relational().runtime();
        let mut seq = 1usize;
        let mut per_part = vec![0usize; partitions as usize];
        per_part[0] = 2.min(params.records_total);
        let rest = params.records_total.saturating_sub(per_part[0]);
        for i in 0..rest {
            per_part[1 + (i % (partitions as usize - 1))] += 1;
        }
        for (idx, &count) in per_part.iter().enumerate() {
            let p = (idx + 1) as u32;
            let mut batch = WorkerIntentBatch::new(format!("axis-p{p}"));
            for _ in 0..count {
                let b = create_padded(seq, p, params.payload_bytes);
                seq += 1;
                batch.intents.extend(b.intents);
            }
            if !batch.intents.is_empty() {
                let out = crate::workload::commit(rt, &exec, &main, batch).unwrap();
                if first_entity.is_none()
                    && let Some(RecordRef::Entity(e)) = out.changed_records.first()
                {
                    first_entity = Some(*e);
                }
                rt.snapshots().release_snapshot(&out.snapshot).unwrap();
            }
        }
        let target = first_entity.expect("at least one entity");
        for i in 0..params.extra_update_commits {
            let out = crate::workload::commit(
                rt,
                &exec,
                &main,
                crate::batches::update(target, 50_000 + i),
            )
            .unwrap();
            rt.snapshots().release_snapshot(&out.snapshot).unwrap();
        }
        let mut held_bases = Vec::with_capacity(params.outstanding_reservations);
        let mut held_preps = Vec::with_capacity(params.outstanding_reservations);
        for i in 0..params.outstanding_reservations {
            let (_, basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
            let mut tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            tx.push_batch(
                create_padded(90_000 + i, 2 + (i as u32 % 3), 16),
                exec.allocation_policy(),
            )
            .unwrap();
            held_preps.push(rt.prepare_branch_transaction(&exec, tx).unwrap());
            held_bases.push(basis);
        }
        assert_eq!(held_preps.len(), params.outstanding_reservations);
        fx.home.checkpoint(&exec).unwrap();
        let (_, view_basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
        live_entities = rt
            .read_truth()
            .read_observation(&exec, &view_basis.observation())
            .unwrap()
            .unwrap()
            .entities()
            .len();
        drop(view_basis);
        commit_count = crate::workload::artifacts_of(&exec, rt).len();
        drop((held_preps, held_bases));
        if params.outstanding_reservations > 0 {
            drop(fx);
        } else {
            crate::durable_run::world::close(fx, &exec);
        }
        disk_bytes = phys_ops::dir_total_bytes(&loc);
    }

    let reopened = open_budgeted_world(&loc, false, &exec);
    let rt = reopened.home.relational().runtime();
    let observed_post_reopen_reservations =
        rt.certification_paged_pending_reservation_count() as usize;
    let reopen_reads = reopened.home.relational().cold_storage_reads();
    let reopen_members = reopen_reads.member_reads as u64;
    let reopen_commits = reopen_reads.commit_reads as u64;

    let before_fork_reads = reopened.home.relational().cold_storage_reads().member_reads as u64;
    let before_fork_disk = phys_ops::dir_total_bytes(&loc);
    let retention = reopened.home.frontier_retention();
    let pin = retention
        .capture_and_pin_frontier(PinSpec {
            scope: PinScope::new(10),
            parent_pin: None,
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        })
        .unwrap();
    let (_, fork_src) = rt.observe_fork_source(&main).unwrap();
    rt.fork_branch(&exec, BranchId("s10-cold-fork".into()), fork_src)
        .unwrap();
    let fork_members =
        (reopened.home.relational().cold_storage_reads().member_reads as u64) - before_fork_reads;
    let fork_disk_delta = phys_ops::dir_total_bytes(&loc).saturating_sub(before_fork_disk);
    drop((pin, retention));

    let before_edit = reopened.home.relational().cold_storage_reads().member_reads as u64;
    let target = first_entity.unwrap();
    let edit_out =
        crate::workload::commit(rt, &exec, &main, crate::batches::update(target, 999_999)).unwrap();
    rt.snapshots().release_snapshot(&edit_out.snapshot).unwrap();
    let edit_members =
        (reopened.home.relational().cold_storage_reads().member_reads as u64) - before_edit;

    let _prime = crate::media_case::with_world_serving(&reopened, |serving| {
        serving.certification_cutover_pin_audit().unwrap()
    });
    let edit2 =
        crate::workload::commit(rt, &exec, &main, crate::batches::update(target, 999_998)).unwrap();
    rt.snapshots().release_snapshot(&edit2.snapshot).unwrap();
    let (carried, pins, oracle, cutover_inspected, cutover_routes) =
        crate::media_case::with_world_serving(&reopened, |serving| {
            serving.certification_cutover_pin_audit().unwrap()
        });
    assert!(carried, "G7: carried cutover must run on second checkpoint");
    assert_eq!(
        pins, oracle,
        "G7: carried cutover roster must equal full-scan oracle"
    );

    crate::durable_run::world::close(reopened, &exec);
    AxisMetrics {
        disk_bytes,
        live_entities,
        commit_count,
        observed_post_reopen_reservations,
        reopen_members,
        reopen_commits,
        fork_members,
        fork_disk_delta,
        edit_members,
        cutover_inspected,
        cutover_routes,
    }
}

fn assert_all_four_costs_bounded(label: &str, x1: &AxisMetrics, x10: &AxisMetrics) {
    assert!(
        x1.reopen_members <= 2 && x10.reopen_members == x1.reopen_members,
        "{label}: bounded reopen members failed: x1={x1:?}, x10={x10:?}"
    );
    assert!(
        x1.reopen_commits < 16 && x10.reopen_commits < 16,
        "{label}: bounded reopen commits failed: x1={x1:?}, x10={x10:?}"
    );
    assert_eq!(
        (x1.fork_members, x10.fork_members),
        (0, 0),
        "{label}: whole-Home fork must fault 0 cold members: x1={x1:?}, x10={x10:?}"
    );
    assert!(
        x10.fork_disk_delta <= x1.fork_disk_delta.saturating_mul(2) + 64 * 1024,
        "{label}: whole-Home fork written bytes must stay O(1): x1={} x10={}",
        x1.fork_disk_delta,
        x10.fork_disk_delta
    );
    assert!(
        x10.edit_members <= x1.edit_members + 8,
        "{label}: O(touched) local edit failed: x1={} x10={}",
        x1.edit_members,
        x10.edit_members
    );
    // Routes sort by each append's random epoch, so the edit rewrites random
    // leaves: at most 3 (records, split, dropped route) of 64 entries + path.
    assert!(
        x1.cutover_inspected.max(x10.cutover_inspected) <= 3 * (64 + 4)
            && x10.cutover_inspected <= x10.cutover_routes + 8
            && (x10.cutover_routes < 200 || x10.cutover_inspected < x10.cutover_routes),
        "{label}: O(touched) carried checkpoint cutover (G7) failed: x1={x1:?}, x10={x10:?}"
    );
}

pub(super) fn run_s10_lightweight_headroom_probe(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    match backend {
        BackendKind::Memory => {
            let rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .residency_budget(constant_budget())
                .build()
                .unwrap();
            let mut first = None;
            for p in 1..=6u32 {
                let out =
                    crate::workload::commit(&rt, &exec, &main, create_padded(p as usize, p, 32))
                        .unwrap();
                first = first.or_else(|| out.changed_records.first().cloned());
                rt.snapshots().release_snapshot(&out.snapshot).unwrap();
            }
            let (_, src) = rt.observe_fork_source(&main).unwrap();
            rt.fork_branch(&exec, BranchId(format!("s10-f-{seed}")), src)
                .unwrap();
            let pin_table = worth_store::pin_table::VolatileRootPinTable::default();
            let fork_pin = pin_table
                .pin(
                    1,
                    None,
                    worth_store::pin_table::RootPinDropPolicy::RetainUntilChildrenDrain,
                    b"s10-mem-fork".to_vec(),
                )
                .unwrap();
            pin_table.expire(fork_pin).unwrap();
            let RecordRef::Entity(e) = first.unwrap() else {
                panic!("ent")
            };
            let out =
                crate::workload::commit(&rt, &exec, &main, crate::batches::update(e, 777)).unwrap();
            rt.snapshots().release_snapshot(&out.snapshot).unwrap();
            assert_eq!(
                rt.inspect_what_happened()
                    .residency_pressure()
                    .unwrap()
                    .head_borrowed_bytes,
                0
            );
        }
        BackendKind::Directory => {
            let m = measure_independent_axis(AxisParams {
                records_total: 12,
                payload_bytes: 64,
                extra_update_commits: 4,
                outstanding_reservations: 2,
            });
            assert_eq!(m.observed_post_reopen_reservations, 2);
            assert!(m.reopen_members <= 2 && m.reopen_commits < 16);
            assert_eq!(m.fork_members, 0);
            assert!(m.edit_members < 12);
            assert!(m.cutover_inspected <= m.cutover_routes.saturating_mul(2) + 8);
        }
    }
}

pub(super) fn run_s10_full_multi_axis_scaling_and_verus_kill() {
    let p = |r, b, u, o| AxisParams::new(r, b, u, o);
    let check_axis =
        |label, x1: &AxisMetrics, x10: &AxisMetrics, live: (usize, usize), res: (usize, usize)| {
            assert_eq!((x1.live_entities, x10.live_entities), live);
            assert_eq!(
                (
                    x1.observed_post_reopen_reservations,
                    x10.observed_post_reopen_reservations
                ),
                res
            );
            assert_all_four_costs_bounded(label, x1, x10);
        };
    // Axis 1: DB size >= 10.0x while record cardinality, commits, and reservations stay fixed!
    let (sz1, sz10) = (
        measure_independent_axis(p(40, 128, 2, 0)),
        measure_independent_axis(p(40, 48 * 1024, 2, 0)),
    );
    assert_eq!(sz1.commit_count, sz10.commit_count);
    assert!(
        sz10.disk_bytes >= sz1.disk_bytes * 10,
        "S10 Axis 1 DB size < 10.0x: {} vs {} ({:.2}x)",
        sz1.disk_bytes,
        sz10.disk_bytes,
        (sz10.disk_bytes as f64) / (sz1.disk_bytes.max(1) as f64)
    );
    check_axis("Axis1-DB-Size", &sz1, &sz10, (40, 40), (0, 0));

    // Axis 2: Record cardinality strictly 10x while inversely scaling per-record payload
    // so total DB size stays bounded near 1x (0.5x..2.0x), proving independence from DB size!
    let (rc1, rc10) = (
        measure_independent_axis(p(20, 4096, 2, 0)),
        measure_independent_axis(p(200, 320, 2, 0)),
    );
    assert_eq!(rc1.commit_count, rc10.commit_count);
    assert!(
        rc10.disk_bytes * 2 >= rc1.disk_bytes && rc10.disk_bytes <= rc1.disk_bytes * 2,
        "S10 Axis 2 DB size must stay bounded near 1x (0.5x..2.0x) across 10x cardinality: rc1={} rc10={} ({:.2}x)",
        rc1.disk_bytes,
        rc10.disk_bytes,
        (rc10.disk_bytes as f64) / (rc1.disk_bytes.max(1) as f64)
    );
    check_axis("Axis2-Cardinality", &rc1, &rc10, (20, 200), (0, 0));

    let (pr1, pr10) = (
        measure_independent_axis(p(12, 48, 2, 4)),
        measure_independent_axis(p(12, 48, 2, 40)),
    );
    assert_eq!(pr1.commit_count, pr10.commit_count);
    check_axis("Axis3-Pending-Reservations", &pr1, &pr10, (12, 12), (4, 40));

    let (ch1, ch10) = (
        measure_independent_axis(p(8, 48, 6, 0)),
        measure_independent_axis(p(8, 48, 96, 0)),
    );
    assert_eq!((ch1.commit_count, ch10.commit_count), (10, 100));
    check_axis("Axis4-Commit-History", &ch1, &ch10, (8, 8), (0, 0));

    verus_mutants::verify_all_three_verus_kernel_mutant_kills();
}
