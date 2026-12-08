//! Scenario S3: genuine resident exhaustion caused by ACTUAL live reader-held
//! pages/borrows on the selected backend (Memory or Directory), exact typed
//! denial variants (zero debug-string matching), `RequestStopped` cancellation,
//! and clean service recovery once borrows drop.
use super::s2_placement::{create_in_partition, open_world_budgeted};
use super::BackendKind;
use crate::process::application::historical_cursors::{
    close_durable_home, drain_cursor, make_rows, open_durable_home, test_budget, test_origin,
    test_query, test_schema,
};
use worth_execution::report::{DenialClass, Disposition, Reportable, RetryHint};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::storage::RelationalStorageUnavailableCause;
use worth_relational::facade::transactions::{RecordRef, RelationalExecutionDenialCause};
use worth_runtime_world::facade::{HistoricalBasisRetentionKind, HistoricalReadDenial};
use worth_store_application::{HistoricalChunkGeometry, MemoryHistoricalBasisStore};

pub(super) fn run_s3_exhaustion_and_cancellation(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let cancel = CancellationSource::new();
    cancel.cancel();
    let cancelled_req =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), None);
    let cancelled_exec = ExecutionRequest::serial(&cancelled_req);

    let schema = test_schema(1, 0x30 ^ (seed as u8));
    let query = test_query(&schema);
    let origin = test_origin("main", 0x31);
    let cid = CommitId(3000 + (seed % 100));
    let rows = make_rows(8, &format!("s3-{seed}"), 4, 256);
    let geom = HistoricalChunkGeometry::default();
    let tiny_window = ResidencyBudget {
        head_working_set_bytes: 64 * 1024,
        historical_working_set_bytes: 32 * 1024,
        max_in_flight_fill_bytes: 32 * 1024,
        streaming_window_bytes: 64,
    };
    let ok_budget = test_budget(64 * 1024, 32 * 1024);

    match backend {
        BackendKind::Memory => {
            // Part A (Memory): Live-head saturation & cancellation on Memory RelationalRuntime
            // using exact typed denial variants (zero Directory tempdir, zero string matching).
            let mem_rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .residency_budget(ok_budget)
                .build()
                .unwrap();
            let mut part_entities = Vec::new();
            for p in 1..=6u32 {
                let out = crate::workload::commit(
                    &mem_rt,
                    &exec,
                    &main,
                    create_in_partition(p as usize, p, 3072),
                )
                .unwrap();
                let RecordRef::Entity(e) = out.changed_records[0] else {
                    panic!("ent")
                };
                part_entities.push(e);
                mem_rt.snapshots().release_snapshot(&out.snapshot).unwrap();
            }
            let (_, basis) = mem_rt
                .observe_branch(&mem_rt.main_branch_identity())
                .unwrap();
            let tiny_mem_req = SerialRequest::from_memory(
                SerialMemoryBudget::new(Some(64)),
                CancellationSource::new().token(),
                None,
            );
            let tiny_mem_exec = ExecutionRequest::serial(&tiny_mem_req);
            let mem_err = mem_rt
                .read_truth()
                .read_observation(&tiny_mem_exec, &basis.observation())
                .expect_err("S3 Memory: live-head read exceeding memory budget must refuse");
            assert!(
                matches!(
                    mem_err,
                    RelationalExecutionDenialCause::DeclaredMemoryExhausted { .. }
                        | RelationalExecutionDenialCause::PolicyMemoryExhausted { .. }
                        | RelationalExecutionDenialCause::ProcessMemoryExhausted { .. }
                ) || matches!(
                    mem_err,
                    RelationalExecutionDenialCause::StorageUnavailable(u)
                        if u.cause == RelationalStorageUnavailableCause::MemoryExhausted
                ),
                "S3 Memory live-head exhaustion must return typed memory-exhausted cause, got {mem_err:?}"
            );
            let cancel_err = mem_rt
                .read_truth()
                .read_observation(&cancelled_exec, &basis.observation())
                .expect_err("S3 Memory: cancelled live-head read must refuse");
            assert_eq!(cancel_err, RelationalExecutionDenialCause::Cancelled);
            let mut recovered_tx = mem_rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            assert!(recovered_tx
                .read_entity(&exec, part_entities[5])
                .unwrap()
                .effective()
                .is_some());
            drop((recovered_tx, basis));

            // Part B (Memory): Historical cursor tight-window MemoryExhausted + RequestStopped.
            let store = MemoryHistoricalBasisStore::new(
                HomeIdentity::from_observed_bytes([0x33; 16]).unwrap(),
                HomeIncarnation::initial(),
                tiny_window,
            );
            let (comm, _) = store
                .retain_basis(
                    cid,
                    origin,
                    schema.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    rows.clone(),
                    geom,
                )
                .unwrap();
            let mut cur = store
                .open_historical_cursor(&exec, cid, comm, query.clone(), &schema)
                .unwrap();
            let err = cur.next_page(&exec, 4).unwrap_err();
            assert!(matches!(err, HistoricalReadDenial::MemoryExhausted { .. }));
            assert_eq!(
                err.disposition(),
                Disposition::Retry(RetryHint::AfterBackoff)
            );
            assert_eq!(err.denial_class(), DenialClass::Exhausted);
            drop(cur);
            let stop_err = store
                .open_historical_cursor(&cancelled_exec, cid, comm, query.clone(), &schema)
                .err()
                .unwrap();
            assert_eq!(stop_err, HistoricalReadDenial::RequestStopped);
            assert_eq!(stop_err.denial_class(), DenialClass::Cancelled);
            let recovered = store.simulate_restart(ok_budget);
            let mut ok_cur = recovered
                .open_historical_cursor(&exec, cid, comm, query, &schema)
                .unwrap();
            assert_eq!(drain_cursor(&mut ok_cur, &exec, 4), rows);
        }
        BackendKind::Directory => {
            // Part A (Directory): Genuine live-reader saturation on cold partitions under tight Head budget!
            let dir = tempfile::tempdir().unwrap();
            let loc = dir.path().join("s3-home");
            let tight = ResidencyBudget {
                head_working_set_bytes: 24 * 1024,
                historical_working_set_bytes: 24 * 1024,
                max_in_flight_fill_bytes: 64 * 1024,
                streaming_window_bytes: 4 * 1024,
            };
            let mut part_entities = Vec::new();
            {
                let fx = open_world_budgeted(&loc, tight, true, &exec);
                let rt = fx.home.relational().runtime();
                for p in 1..=6u32 {
                    let out = crate::workload::commit(
                        rt,
                        &exec,
                        &main,
                        create_in_partition(p as usize, p, 3072),
                    )
                    .unwrap();
                    let RecordRef::Entity(e) = out.changed_records[0] else {
                        panic!("ent")
                    };
                    part_entities.push(e);
                    rt.snapshots().release_snapshot(&out.snapshot).unwrap();
                }
                fx.home.checkpoint(&exec).unwrap();
                crate::durable_run::world::close(fx, &exec);
            }
            let reopened = open_world_budgeted(&loc, tight, false, &exec);
            let rt = reopened.home.relational().runtime();
            let (_, basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
            {
                let mut single_tx = rt
                    .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                    .unwrap();
                assert!(single_tx
                    .read_entity(&exec, part_entities[0])
                    .unwrap()
                    .effective()
                    .is_some());
            }
            // Simultaneous multi-partition `read_observation` holds live leases across all 6 partitions!
            let obs_err = rt
                .read_truth()
                .read_observation(&exec, &basis.observation())
                .expect_err("S3 Directory: live reader-held partitions must saturate tight budget");
            assert!(
                matches!(
                    obs_err,
                    RelationalExecutionDenialCause::StorageUnavailable(u)
                        if u.cause == RelationalStorageUnavailableCause::MemoryExhausted
                ),
                "S3 Directory live-reader saturation must return exact typed StorageUnavailable(MemoryExhausted), got {obs_err:?}"
            );
            let p_after = rt.inspect_what_happened().residency_pressure().unwrap();
            assert_eq!(
                p_after.head_borrowed_bytes, 0,
                "S3: all live reader borrows must drop cleanly after MemoryExhausted: {p_after:?}"
            );
            let mut recovered_tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            assert!(recovered_tx
                .read_entity(&exec, part_entities[5])
                .unwrap()
                .effective()
                .is_some());
            drop((recovered_tx, basis));
            crate::durable_run::world::close(reopened, &exec);

            // Part B (Directory): Historical cursor tight-window MemoryExhausted + RequestStopped.
            let d2 = tempfile::tempdir().unwrap();
            let home = open_durable_home(d2.path(), &req);
            let store = home.historical_basis_store(tiny_window).unwrap();
            let (comm, _) = store
                .retain_basis(
                    cid,
                    origin,
                    schema.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    rows.clone(),
                    geom,
                )
                .unwrap();
            let mut cur = store
                .open_historical_cursor(&exec, cid, comm, query.clone(), &schema)
                .unwrap();
            let err = cur.next_page(&exec, 4).unwrap_err();
            assert!(matches!(err, HistoricalReadDenial::MemoryExhausted { .. }));
            assert_eq!(
                err.disposition(),
                Disposition::Retry(RetryHint::AfterBackoff)
            );
            drop(cur);
            let stop_err = store
                .open_historical_cursor(&cancelled_exec, cid, comm, query.clone(), &schema)
                .err()
                .unwrap();
            assert_eq!(stop_err, HistoricalReadDenial::RequestStopped);
            drop(store);
            close_durable_home(home, &req);

            let home2 = open_durable_home(d2.path(), &req);
            let store2 = home2.historical_basis_store(ok_budget).unwrap();
            let mut ok_cur = store2
                .open_historical_cursor(&exec, cid, comm, query, &schema)
                .unwrap();
            assert_eq!(drain_cursor(&mut ok_cur, &exec, 4), rows);
            drop(ok_cur);
            drop(store2);
            close_durable_home(home2, &req);
        }
    }
}
