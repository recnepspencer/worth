//! Directory backend execution for Scenario S5 (retained historical basis
//! cursors across consolidation, auxiliary-index discard, reopen, and both
//! concurrent resume-vs-prune orderings).
use super::s5_cursors::{advance_real_branch_head, query_for, seed_real_branch_revision};
use crate::process::application::historical_cursors::{
    close_durable_home, drain_cursor, open_durable_home,
};
use std::sync::Barrier;
use worth_execution::report::{Disposition, Reportable};
use worth_execution::{ExecutionRequest, SerialRequest};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_runtime_world::facade::{
    HistoricalBasisRetentionKind, HistoricalReadDenial, PROJECTION_CANONICAL_FULL,
    PROJECTION_CANONICAL_HEAD_ONLY,
};
use worth_store::pin_table::RootPinState;
use worth_store_application::HistoricalChunkGeometry;

pub(super) fn run_s5_directory(
    req: &SerialRequest,
    exec: &ExecutionRequest<'_, '_>,
    budget: ResidencyBudget,
    main: &BranchId,
    branch: &BranchId,
    schema_id: SchemaId,
    schema_ver: SchemaVersionId,
    geom: HistoricalChunkGeometry,
) {
    let dir = tempfile::tempdir().unwrap();
    let (c1, c1_rows, schema_v1, wire, p1_rows, pin_c1, target) = {
        let home = open_durable_home(dir.path(), req);
        let rt = home.relational().runtime();
        let c0 = crate::workload::commit(rt, exec, main, crate::batches::create(1)).unwrap();
        rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
        let (_, src) = rt.observe_fork_source(main).unwrap();
        rt.fork_branch(exec, branch.clone(), src).unwrap();
        let target = seed_real_branch_revision(rt, exec, branch, 10);

        let store = home.historical_basis_store(budget).unwrap();
        let receipt1 = store
            .retain_relational_branch_revision(
                rt,
                exec,
                branch,
                schema_id.clone(),
                schema_ver,
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::PinLease,
                geom,
            )
            .unwrap();
        assert!(store.auxiliary_index_count() > 0);
        let q_full = query_for(&receipt1.schema_version, PROJECTION_CANONICAL_FULL);
        let mut full_cur = store
            .open_historical_cursor(
                exec,
                receipt1.commit_id,
                receipt1.root_semantic_commitment,
                q_full.clone(),
                &receipt1.schema_version,
            )
            .unwrap();
        let c1_rows = drain_cursor(&mut full_cur, exec, 4);
        drop(full_cur);
        assert!(c1_rows.len() >= 4);

        let mut cur = store
            .open_historical_cursor(
                exec,
                receipt1.commit_id,
                receipt1.root_semantic_commitment,
                q_full.clone(),
                &receipt1.schema_version,
            )
            .unwrap();
        let p1 = cur.next_page(exec, 2).unwrap();
        let wire = p1.checkpoint_token().encode_wire();
        drop(cur);

        advance_real_branch_head(rt, exec, branch, target);
        let head_receipt = store
            .retain_relational_branch_revision(
                rt,
                exec,
                branch,
                schema_id.clone(),
                schema_ver,
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::LiveBranch,
                geom,
            )
            .unwrap();
        assert_ne!(head_receipt.commit_id, receipt1.commit_id);
        let (post_comm, new_pin) = store.consolidate_basis(receipt1.commit_id).unwrap();
        assert_eq!(post_comm, receipt1.root_semantic_commitment);
        assert!(store.discard_auxiliary_indexes() > 0 && store.auxiliary_index_count() == 0);
        let mut without_idx = store
            .resume_cursor_wire(exec, &wire, q_full, &receipt1.schema_version)
            .unwrap();
        assert_eq!(drain_cursor(&mut without_idx, exec, 4), c1_rows[2..]);
        drop(without_idx);
        drop(store);
        close_durable_home(home, req);
        (
            receipt1.commit_id,
            c1_rows,
            receipt1.schema_version,
            wire,
            p1.into_rows(),
            new_pin,
            target,
        )
    };

    let home2 = open_durable_home(dir.path(), req);
    let rt2 = home2.relational().runtime();
    let store2 = home2.historical_basis_store(budget).unwrap();
    let store2_prune = home2.historical_basis_store(budget).unwrap();
    let q_full = query_for(&schema_v1, PROJECTION_CANONICAL_FULL);
    let q_head = query_for(&schema_v1, PROJECTION_CANONICAL_HEAD_ONLY);
    assert!(matches!(
        store2
            .resume_cursor_wire(exec, &wire, q_head, &schema_v1)
            .err(),
        Some(HistoricalReadDenial::UnsupportedHistoricalMeaning { .. })
    ));
    let mut tampered = wire.clone().into_bytes();
    let last = tampered.len() - 2;
    tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
    let bad = store2
        .resume_cursor_wire(
            exec,
            &String::from_utf8(tampered).unwrap(),
            q_full.clone(),
            &schema_v1,
        )
        .err()
        .unwrap();
    assert!(matches!(bad, HistoricalReadDenial::CorruptStorage { .. }));
    assert_eq!(bad.disposition(), Disposition::Escalate);

    let bar = Barrier::new(2);
    let combined = std::thread::scope(|scope| {
        let pruner = scope.spawn(|| {
            bar.wait();
            store2_prune.prune_basis(c1).unwrap()
        });
        let mut resumed = store2
            .resume_cursor_wire(exec, &wire, q_full.clone(), &schema_v1)
            .unwrap();
        bar.wait();
        assert_eq!(pruner.join().unwrap(), Some(RootPinState::Expiring));
        let mut out = p1_rows;
        out.extend(drain_cursor(&mut resumed, exec, 4));
        drop(resumed);
        out
    });
    assert_eq!(
        combined, c1_rows,
        "S5 Directory cursor must serve c1, never rebind to HEAD"
    );
    let _ = store2_prune.settle_drained_pins().unwrap();
    assert_eq!(store2.raw_pin_state(pin_c1), Some(RootPinState::Expired));

    let u3 =
        crate::workload::commit(rt2, exec, branch, crate::batches::update(target, 777)).unwrap();
    rt2.snapshots().release_snapshot(&u3.snapshot).unwrap();
    let receipt2 = store2
        .retain_relational_branch_revision(
            rt2,
            exec,
            branch,
            schema_id,
            schema_ver,
            &[KindId(1)],
            &[],
            HistoricalBasisRetentionKind::PinLease,
            geom,
        )
        .unwrap();
    let c_o2 = receipt2.commit_id;
    let adv = crate::workload::commit(rt2, exec, branch, crate::batches::create(888)).unwrap();
    rt2.snapshots().release_snapshot(&adv.snapshot).unwrap();
    let mut cur2 = store2
        .open_historical_cursor(
            exec,
            c_o2,
            receipt2.root_semantic_commitment,
            q_full.clone(),
            &receipt2.schema_version,
        )
        .unwrap();
    let wire2 = cur2
        .next_page(exec, 2)
        .unwrap()
        .checkpoint_token()
        .encode_wire();
    drop(cur2);
    assert_eq!(
        store2_prune.prune_basis(c_o2).unwrap(),
        Some(RootPinState::Expired)
    );
    assert_eq!(
        store2.raw_pin_state(receipt2.pin_id),
        Some(RootPinState::Expired)
    );
    let pruned_err = store2
        .resume_cursor_wire(exec, &wire2, q_full, &receipt2.schema_version)
        .err()
        .unwrap();
    assert_eq!(
        pruned_err,
        HistoricalReadDenial::HistoryUnavailable { commit_id: c_o2 }
    );
    assert_eq!(pruned_err.disposition(), Disposition::Final);
    drop((store2, store2_prune));
    close_durable_home(home2, req);
}
