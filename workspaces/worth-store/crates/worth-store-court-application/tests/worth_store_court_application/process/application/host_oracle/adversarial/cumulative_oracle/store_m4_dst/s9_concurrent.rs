//! Scenario S9: Truly concurrent mid-preparation (synchronized INSIDE
//! `prepare_branch_transaction` via `certification_arm_preparation_rendezvous_for_test`)
//! + Home-frontier composition at FIFO cutover + EXACT
//! `RelationalPublicationDenial::Archived` refusal + reopen verification.
use super::BackendKind;
use crate::process::application::historical_cursors::{close_durable_home, open_durable_home};
use std::sync::{Arc, Barrier};
use worth_execution::ExecutionRequest;
use worth_relational::facade::branch::RelationalBranchLifecyclePosture;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::mvcc::{
    RelationalPublicationDenial, RelationalPublicationOutcome, RelationalTransactionIntent,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::RecordRef;

fn read_entity_rendered(
    rt: &RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    entity: worth_relational::facade::identity::EntityId,
) -> Option<String> {
    let id = rt.branch_identity(branch).unwrap();
    let (_, basis) = rt.observe_branch(&id).unwrap();
    let mut tx = rt
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    tx.read_entity(exec, entity)
        .unwrap()
        .effective()
        .map(|v| format!("{v:?}"))
}

pub(super) fn run_s9_concurrent_prep_and_archive_race(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let ba = BranchId(format!("s9-a-{seed}"));
    let bb = BranchId(format!("s9-b-{seed}"));
    let bc = BranchId(format!("s9-c-{seed}"));

    let run_on_runtime = |rt: &RelationalRuntime| {
        let c0 = crate::workload::commit(rt, &exec, &main, crate::batches::create(1)).unwrap();
        let RecordRef::Entity(ent_c0) = c0.changed_records[0] else {
            panic!("c0 entity")
        };
        rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
        for name in [&ba, &bb, &bc] {
            let (_, src) = rt.observe_fork_source(&main).unwrap();
            rt.fork_branch(&exec, name.clone(), src).unwrap();
        }
        // Synchronize both threads INSIDE `prepare_branch_transaction` (between validation and
        // proposal finalization) so both are genuinely mid-preparation concurrently on the same frontier!
        let (ba_ref, bb_ref) = (&ba, &bb);
        let mid_prep_barrier = Arc::new(Barrier::new(2));
        let (prep_a, prep_b) = std::thread::scope(|scope| {
            let b_a = Arc::clone(&mid_prep_barrier);
            let h_a = scope.spawn(move || {
                let rq = crate::workload::serial_request();
                let ex = ExecutionRequest::serial(&rq);
                let id = rt.branch_identity(ba_ref).unwrap();
                let (_, basis) = rt.observe_branch(&id).unwrap();
                let mut tx = rt
                    .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                    .unwrap();
                tx.push_batch(crate::batches::create(100), ex.allocation_policy())
                    .unwrap();
                RelationalRuntime::certification_arm_preparation_rendezvous_for_test(b_a);
                rt.prepare_branch_transaction(&ex, tx).unwrap()
            });
            let b_b = Arc::clone(&mid_prep_barrier);
            let h_b = scope.spawn(move || {
                let rq = crate::workload::serial_request();
                let ex = ExecutionRequest::serial(&rq);
                let id = rt.branch_identity(bb_ref).unwrap();
                let (_, basis) = rt.observe_branch(&id).unwrap();
                let mut tx = rt
                    .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                    .unwrap();
                tx.push_batch(crate::batches::create(200), ex.allocation_policy())
                    .unwrap();
                RelationalRuntime::certification_arm_preparation_rendezvous_for_test(b_b);
                rt.prepare_branch_transaction(&ex, tx).unwrap()
            });
            (h_a.join().unwrap(), h_b.join().unwrap())
        });
        let RelationalPublicationOutcome::Performed(perf_a) =
            rt.publication_port().compare_and_publish(&exec, prep_a)
        else {
            panic!("S9: branch A prepared commit must publish");
        };
        let done_a = rt.settle_performed_publication(perf_a).unwrap();
        let RecordRef::Entity(ent_a) = done_a.changed_records[0] else {
            panic!("ent_a")
        };
        rt.snapshots().release_snapshot(&done_a.snapshot).unwrap();

        let RelationalPublicationOutcome::Performed(perf_b) =
            rt.publication_port().compare_and_publish(&exec, prep_b)
        else {
            panic!("S9: branch B prepared commit must revalidate and compose onto A's frontier");
        };
        let done_b = rt.settle_performed_publication(perf_b).unwrap();
        let RecordRef::Entity(ent_b) = done_b.changed_records[0] else {
            panic!("ent_b")
        };
        rt.snapshots().release_snapshot(&done_b.snapshot).unwrap();
        assert_ne!(ent_a, ent_b);

        let val_c0 = read_entity_rendered(rt, &exec, &main, ent_c0).expect("c0 readable");
        let val_a = read_entity_rendered(rt, &exec, &ba, ent_a).expect("ent_a readable on A");
        let val_b = read_entity_rendered(rt, &exec, &bb, ent_b).expect("ent_b readable on B");
        assert!(val_a.contains("entity-100"), "val_a={val_a}");
        assert!(val_b.contains("entity-200"), "val_b={val_b}");

        let c_id = rt.branch_identity(&bc).unwrap();
        let (_, c_basis) = rt.observe_branch(&c_id).unwrap();
        let mut tx_c = rt
            .begin_branch_transaction(&c_basis, RelationalTransactionIntent::ordinary())
            .unwrap();
        tx_c.push_batch(crate::batches::create(300), exec.allocation_policy())
            .unwrap();
        let prep_c = rt.prepare_branch_transaction(&exec, tx_c).unwrap();
        rt.owner_component_services()
            .lifecycle_port()
            .archive_branch(&exec, &c_id)
            .unwrap();
        let outcome_c = rt.publication_port().compare_and_publish(&exec, prep_c);
        assert!(
            matches!(
                outcome_c,
                RelationalPublicationOutcome::Denied(RelationalPublicationDenial::Archived)
            ),
            "S9: prepared candidate racing archive_branch MUST return exact Archived denial, got {outcome_c:?}"
        );
        (ent_c0, ent_a, ent_b, val_c0, val_a, val_b)
    };

    let assert_exact_branches =
        |rt: &RelationalRuntime, ent_c0, ent_a, ent_b, val_c0: &str, val_a: &str, val_b: &str| {
            assert_eq!(
                read_entity_rendered(rt, &exec, &ba, ent_c0).as_deref(),
                Some(val_c0)
            );
            assert_eq!(
                read_entity_rendered(rt, &exec, &ba, ent_a).as_deref(),
                Some(val_a)
            );
            assert_eq!(read_entity_rendered(rt, &exec, &ba, ent_b), None);
            assert_eq!(
                read_entity_rendered(rt, &exec, &bb, ent_c0).as_deref(),
                Some(val_c0)
            );
            assert_eq!(
                read_entity_rendered(rt, &exec, &bb, ent_b).as_deref(),
                Some(val_b)
            );
            assert_eq!(read_entity_rendered(rt, &exec, &bb, ent_a), None);
            assert_eq!(
                rt.branch_reference_state(&bc).unwrap().lifecycle_posture(),
                RelationalBranchLifecyclePosture::Archived
            );
        };

    match backend {
        BackendKind::Memory => {
            let rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .build()
                .unwrap();
            let (e0, ea, eb, v0, va, vb) = run_on_runtime(&rt);
            assert_exact_branches(&rt, e0, ea, eb, &v0, &va, &vb);
            let pin_table = worth_store::pin_table::VolatileRootPinTable::default();
            let p = pin_table
                .pin(
                    1,
                    None,
                    worth_store::pin_table::RootPinDropPolicy::RetainUntilChildrenDrain,
                    b"s9-mem-frontier".to_vec(),
                )
                .unwrap();
            pin_table.expire(p).unwrap();
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let (e0, ea, eb, v0, va, vb) = {
                let home = open_durable_home(dir.path(), &req);
                let res = run_on_runtime(home.relational().runtime());
                home.relational()
                    .runtime()
                    .durability_authority()
                    .checkpoint(&exec)
                    .unwrap();
                close_durable_home(home, &req);
                res
            };
            let reopened = open_durable_home(dir.path(), &req);
            assert_exact_branches(reopened.relational().runtime(), e0, ea, eb, &v0, &va, &vb);
            close_durable_home(reopened, &req);
        }
    }
}
