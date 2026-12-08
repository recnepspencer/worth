//! Scenario S5: `RetainedBasisToken` captured from a REAL production
//! `RelationalRuntime` branch whose live `HEAD` advances past the retained
//! basis commit, across consolidation, auxiliary-index discard, reopen, and
//! BOTH real concurrent/interleaved resume-vs-prune orderings on Memory & Directory.
use super::BackendKind;
use crate::process::application::historical_cursors::{drain_cursor, test_budget, test_schema};
use std::sync::Barrier;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_relational::facade::transactions::RecordRef;
use worth_runtime_world::facade::{
    CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalQueryContract,
    HistoricalReadDenial, SchemaVersionIdentity, ORDERING_CANONICAL_ASC, PROJECTION_CANONICAL_FULL,
    PROJECTION_CANONICAL_HEAD_ONLY,
};
use worth_store::pin_table::RootPinState;
use worth_store_application::{
    capture_relational_branch_revision, HistoricalChunkGeometry, MemoryHistoricalBasisStore,
};

pub(super) fn seed_real_branch_revision(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    base_step: usize,
) -> worth_relational::facade::identity::EntityId {
    let mut first = None;
    for k in 0..4usize {
        let out = crate::workload::commit(rt, exec, branch, crate::batches::create(base_step + k))
            .unwrap();
        if first.is_none()
            && let Some(RecordRef::Entity(e)) = out.changed_records.first()
        {
            first = Some(*e);
        }
        rt.snapshots().release_snapshot(&out.snapshot).unwrap();
    }
    let target = first.unwrap();
    for upd in 0..2usize {
        let out = crate::workload::commit(
            rt,
            exec,
            branch,
            crate::batches::update(target, base_step + 100 + upd),
        )
        .unwrap();
        rt.snapshots().release_snapshot(&out.snapshot).unwrap();
    }
    target
}

pub(super) fn advance_real_branch_head(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    target: worth_relational::facade::identity::EntityId,
) {
    for extra in 0..2usize {
        let u = crate::workload::commit(
            rt,
            exec,
            branch,
            crate::batches::update(target, 500 + extra),
        )
        .unwrap();
        rt.snapshots().release_snapshot(&u.snapshot).unwrap();
        let n =
            crate::workload::commit(rt, exec, branch, crate::batches::create(600 + extra)).unwrap();
        rt.snapshots().release_snapshot(&n.snapshot).unwrap();
    }
}

pub(super) fn query_for(
    schema: &SchemaVersionIdentity,
    projection: &'static str,
) -> HistoricalQueryContract {
    HistoricalQueryContract::new(
        schema.clone(),
        CanonicalKeyDomain::Entity,
        Some(KindId(1)),
        projection,
        ORDERING_CANONICAL_ASC,
    )
}

pub(super) fn run_s5_historical_cursors_and_index_discard(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let budget = test_budget(128 * 1024, 64 * 1024);
    let main = BranchId("main".into());
    let branch = BranchId(format!("s5-prod-{seed}"));
    let schema_id = SchemaId(format!("m4.s5.prod.{seed}"));
    let schema_ver = SchemaVersionId(1);
    let schema_v2 = test_schema(2, 0x51 ^ (seed as u8));
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 2,
        inline_history_limit: 1,
        continuation_page_versions: 1,
        layered_initial: true,
    };

    match backend {
        BackendKind::Memory => {
            let rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .build()
                .unwrap();
            let c0 = crate::workload::commit(&rt, &exec, &main, crate::batches::create(1)).unwrap();
            rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
            let (_, src) = rt.observe_fork_source(&main).unwrap();
            rt.fork_branch(&exec, branch.clone(), src).unwrap();
            let target = seed_real_branch_revision(&rt, &exec, &branch, 10);

            // Retain REAL production RelationalRuntime branch revision `c1`!
            let cap1 = capture_relational_branch_revision(
                &rt,
                &exec,
                &branch,
                schema_id.clone(),
                schema_ver,
                &[KindId(1)],
                &[],
            )
            .unwrap();
            let c1 = cap1.commit_id;
            let c1_rows = cap1.rows.clone();
            let schema_v1 = cap1.schema_version.clone();
            let q_full = query_for(&schema_v1, PROJECTION_CANONICAL_FULL);
            let q_head = query_for(&schema_v1, PROJECTION_CANONICAL_HEAD_ONLY);
            let mem = MemoryHistoricalBasisStore::new(
                HomeIdentity::from_observed_bytes([0x55; 16]).unwrap(),
                HomeIncarnation::initial(),
                budget,
            );
            let (comm1, _) = mem
                .retain_basis(
                    c1,
                    cap1.branch_origin.clone(),
                    schema_v1.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    c1_rows.clone(),
                    geom,
                )
                .unwrap();
            assert!(mem.auxiliary_index_count() > 0);
            let mut cur = mem
                .open_historical_cursor(&exec, c1, comm1, q_full.clone(), &schema_v1)
                .unwrap();
            let p1 = cur.next_page(&exec, 2).unwrap();
            let wire = p1.checkpoint_token().encode_wire();
            drop(cur);

            // Advance the REAL production RelationalRuntime branch `HEAD` past `c1`!
            advance_real_branch_head(&rt, &exec, &branch, target);
            let cap_head = capture_relational_branch_revision(
                &rt,
                &exec,
                &branch,
                schema_id.clone(),
                schema_ver,
                &[KindId(1)],
                &[],
            )
            .unwrap();
            assert_ne!(cap_head.commit_id, c1);
            assert_ne!(cap_head.rows, c1_rows);
            mem.retain_basis(
                cap_head.commit_id,
                cap_head.branch_origin,
                cap_head.schema_version,
                HistoricalBasisRetentionKind::LiveBranch,
                cap_head.rows,
                geom,
            )
            .unwrap();
            let (post_comm, pin_c1) = mem.consolidate_basis(c1).unwrap();
            assert_eq!(post_comm, comm1);
            assert!(mem.discard_auxiliary_indexes() > 0 && mem.auxiliary_index_count() == 0);

            let restarted = mem.simulate_restart(budget);
            assert!(matches!(
                restarted
                    .resume_cursor_wire(&exec, &wire, q_head, &schema_v1)
                    .err(),
                Some(HistoricalReadDenial::UnsupportedHistoricalMeaning { .. })
            ));
            assert!(matches!(
                restarted
                    .resume_cursor_wire(&exec, &wire, q_full.clone(), &schema_v2)
                    .err(),
                Some(HistoricalReadDenial::UnsupportedHistoricalMeaning { .. })
            ));

            // Concurrent Ordering 1: resume holds live loan across thread-synchronized prune -> Expiring!
            let bar = Barrier::new(2);
            let combined = std::thread::scope(|scope| {
                let pruner = scope.spawn(|| {
                    bar.wait();
                    restarted.prune_basis(c1).unwrap()
                });
                let mut resumed = restarted
                    .resume_cursor_wire(&exec, &wire, q_full.clone(), &schema_v1)
                    .unwrap();
                bar.wait();
                assert_eq!(pruner.join().unwrap(), Some(RootPinState::Expiring));
                let mut out = p1.into_rows();
                out.extend(drain_cursor(&mut resumed, &exec, 2));
                drop(resumed);
                out
            });
            assert_eq!(combined, c1_rows);
            assert_eq!(restarted.pin_state(c1), None);
            assert_eq!(
                restarted
                    .resume_cursor_wire(&exec, &wire, q_full.clone(), &schema_v1)
                    .err(),
                Some(HistoricalReadDenial::HistoryUnavailable { commit_id: c1 })
            );
            let _ = pin_c1;

            // Ordering 2: advance to a fresh revision, retain it, advance HEAD again, prune first!
            let u3 =
                crate::workload::commit(&rt, &exec, &branch, crate::batches::update(target, 699))
                    .unwrap();
            rt.snapshots().release_snapshot(&u3.snapshot).unwrap();
            let cap_o2 = capture_relational_branch_revision(
                &rt,
                &exec,
                &branch,
                schema_id,
                schema_ver,
                &[KindId(1)],
                &[],
            )
            .unwrap();
            let c_o2 = cap_o2.commit_id;
            let adv =
                crate::workload::commit(&rt, &exec, &branch, crate::batches::create(700)).unwrap();
            rt.snapshots().release_snapshot(&adv.snapshot).unwrap();
            let (comm_o2, _) = restarted
                .retain_basis(
                    c_o2,
                    cap_o2.branch_origin,
                    cap_o2.schema_version,
                    HistoricalBasisRetentionKind::PinLease,
                    cap_o2.rows,
                    geom,
                )
                .unwrap();
            let mut cur2 = restarted
                .open_historical_cursor(&exec, c_o2, comm_o2, q_full.clone(), &schema_v1)
                .unwrap();
            let tok2 = cur2.next_page(&exec, 2).unwrap().checkpoint_token().clone();
            drop(cur2);
            assert_eq!(
                restarted.prune_basis(c_o2).unwrap(),
                Some(RootPinState::Expired)
            );
            assert_eq!(
                restarted
                    .resume_cursor(&exec, &tok2, q_full, &schema_v1)
                    .err(),
                Some(HistoricalReadDenial::HistoryUnavailable { commit_id: c_o2 })
            );
        }
        BackendKind::Directory => super::s5_cursors_dir::run_s5_directory(
            &req, &exec, budget, &main, &branch, schema_id, schema_ver, geom,
        ),
    }
}
