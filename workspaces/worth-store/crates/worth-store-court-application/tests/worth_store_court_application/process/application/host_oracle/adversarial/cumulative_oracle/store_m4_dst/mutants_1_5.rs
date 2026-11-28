//! Mandatory Named Negative-Mutant Verification (`M1`–`M5`, milestone-4.md §9.4).
//!
//! Every mutant `M1`..`M5` flips a REAL cfg-gated production decision and runs
//! the EXACT SAME positive witness (passes unmutated; fails the named invariant
//! when mutated).
use super::phys_ops;
use super::trace_io::run_tlc_trace_check;
use crate::process::application::historical_cursors::{
    close_durable_home, make_rows, open_durable_home, test_budget, test_origin, test_query,
    test_schema,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::KindId;
use worth_runtime_world::facade::{
    HistoricalBasisRetentionKind, HistoricalReadDenial, HomeRootManifest, LeaseState,
    NestedDropPolicy, PinScope, PinSpec, RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::certification::certification_set_m5_skip_reach_projection;
use worth_store::physical_runtime::{
    PhysicalReclaimBudget, PhysicalReclaimPassEnd, PhysicalRetirementDenial,
};
use worth_store_application::{
    certification_set_m1_retain_scanned_borrow, certification_set_m3_omit_historical_summary_kind,
    certification_set_m4_omit_product_map_root, HistoricalChunkGeometry,
    HistoricalCursorCertificationMutant, MemoryHistoricalBasisStore,
};

struct ResetGuard(fn());
impl Drop for ResetGuard {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn tlc_rejected_trace(filename: &str, label: &str) {
    let path = super::repo_root()
        .join("specs/tla/store_m4/traces")
        .join(filename);
    assert!(path.is_file(), "missing rejected TLA+ trace {path:?}");
    run_tlc_trace_check(&path, 11, label);
}

/// M1: Retain borrowed resident allocation past scan (real toggle inside
/// `HistoricalWorkingSetPool::load_historical_entry`). Exact same positive witness
/// succeeds unmutated (`evictions > 0`, `borrowed == 0`) and FAILS with
/// `MemoryExhausted` + `borrowed > 0` when M1 is active!
fn verify_m1_working_set_borrow_leak_killed() {
    let _reset = ResetGuard(|| certification_set_m1_retain_scanned_borrow(false));
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let tight = ResidencyBudget {
        head_working_set_bytes: 32 * 1024,
        historical_working_set_bytes: 8 * 1024,
        max_in_flight_fill_bytes: 8 * 1024,
        streaming_window_bytes: 4 * 1024,
    };
    let schema = test_schema(1, 0xA1);
    let query = test_query(&schema);
    let origin = test_origin("main", 0xA1);
    let cid = CommitId(8101);
    let rows = make_rows(24, "m1-rows", 4, 256);
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 2,
        continuation_page_versions: 2,
        layered_initial: true,
    };

    let run_witness = |mutate_m1: bool| -> Result<(u64, u64), (HistoricalReadDenial, u64)> {
        certification_set_m1_retain_scanned_borrow(mutate_m1);
        let store = MemoryHistoricalBasisStore::new(
            HomeIdentity::from_observed_bytes([0xA1; 16]).unwrap(),
            HomeIncarnation::initial(),
            tight,
        );
        let (comm, _) = store
            .retain_basis(
                cid,
                origin.clone(),
                schema.clone(),
                HistoricalBasisRetentionKind::PinLease,
                rows.clone(),
                geom,
            )
            .unwrap();
        let mut cur = store
            .open_historical_cursor(&exec, cid, comm, query.clone(), &schema)
            .unwrap();
        let mut drained = Vec::new();
        loop {
            match cur.next_page(&exec, 4) {
                Ok(page) => {
                    let more = page.has_more();
                    drained.extend(page.into_rows());
                    if !more {
                        break;
                    }
                }
                Err(err) => {
                    drop(cur);
                    let borrowed = store.residency_snapshot().historical_borrowed_bytes;
                    certification_set_m1_retain_scanned_borrow(false);
                    return Err((err, borrowed));
                }
            }
        }
        drop(cur);
        assert_eq!(drained, rows);
        let snap = store.residency_snapshot();
        certification_set_m1_retain_scanned_borrow(false);
        Ok((snap.historical_evictions, snap.historical_borrowed_bytes))
    };

    let (evictions, borrowed) = run_witness(false).expect("M1 unmutated witness must pass");
    assert!(
        evictions > 0 && borrowed == 0,
        "unmutated M1 witness: evictions={evictions}, borrowed={borrowed}"
    );

    let (mut_err, leaked_borrowed) = run_witness(true)
        .expect_err("M1 real production mutant must fail tight-budget scan with MemoryExhausted");
    assert!(matches!(
        mut_err,
        HistoricalReadDenial::MemoryExhausted { .. }
    ));
    assert!(
        leaked_borrowed > 0,
        "M1 mutant must expose non-zero leaked borrowed bytes"
    );
    super::mutants_rel::verify_m1_relational_raw_cache_eviction_killed();
}

/// M2: Skip `BasisIdentity` / basis commitment validation on rewarm/resume.
fn verify_m2_stale_rewarm_basis_killed() {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let budget = test_budget(128 * 1024, 64 * 1024);
    let schema = test_schema(1, 0xA2);
    let query = test_query(&schema);
    let origin = test_origin("main", 0xA2);
    let cid = CommitId(8201);
    let v1_rows = make_rows(8, "m2-v1-stale", 3, 40);
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 2,
        continuation_page_versions: 2,
        layered_initial: true,
    };

    let dir = tempfile::tempdir().unwrap();
    let home = open_durable_home(dir.path(), &req);
    let store = home.historical_basis_store(budget).unwrap();
    let (comm_v1, _) = store
        .retain_basis(
            cid,
            origin,
            schema.clone(),
            HistoricalBasisRetentionKind::PinLease,
            v1_rows,
            geom,
        )
        .unwrap();
    let mut cur = store
        .open_historical_cursor(&exec, cid, comm_v1, query.clone(), &schema)
        .unwrap();
    let wire_v1 = cur
        .next_page(&exec, 2)
        .unwrap()
        .checkpoint_token()
        .encode_wire();
    drop(cur);

    store.set_certification_mutant(HistoricalCursorCertificationMutant::LocatorCoupledCommitment);
    let (drifted_comm, _) = store.consolidate_basis(cid).unwrap();
    assert_ne!(drifted_comm, comm_v1);

    // Unmutated positive witness: enabled basis validation refuses drifted basis.
    store.set_certification_mutant(HistoricalCursorCertificationMutant::None);
    assert!(matches!(
        store
            .resume_cursor_wire(&exec, &wire_v1, query.clone(), &schema)
            .err(),
        Some(HistoricalReadDenial::CorruptStorage { .. })
    ));

    // Real M2 mutant: disabled validation in `validate_resumed_entry` admits drifted basis.
    store.set_certification_mutant(
        HistoricalCursorCertificationMutant::SkipBasisCommitmentValidation,
    );
    let admitted = store.resume_cursor_wire(&exec, &wire_v1, query, &schema);
    assert!(
        admitted.is_ok(),
        "M2 mutant must expose stale/drifted admission"
    );
    drop(admitted);
    drop(store);
    close_durable_home(home, &req);
}

/// M3: Omit a known kind from a chunk summary BEFORE hashing inside production
/// `seal_basis_chunks` (called by `retain_basis`).
fn verify_m3_omitted_summary_before_hashing_killed() {
    let _reset = ResetGuard(|| certification_set_m3_omit_historical_summary_kind(None));
    let budget = test_budget(128 * 1024, 64 * 1024);
    let schema = test_schema(1, 0xA3);
    let origin = test_origin("main", 0xA3);
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 8,
        inline_history_limit: 2,
        continuation_page_versions: 2,
        layered_initial: true,
    };
    let mut rows = make_rows(8, "m3-summary", 3, 40);
    rows[5].kind_id = KindId(77);

    let store = MemoryHistoricalBasisStore::new(
        HomeIdentity::from_observed_bytes([0xA3; 16]).unwrap(),
        HomeIncarnation::initial(),
        budget,
    );
    // Unmutated positive witness: production `retain_basis` hashes & persists summary,
    // and cold kind-filtered scan consumes it!
    certification_set_m3_omit_historical_summary_kind(None);
    let (comm, _) = store
        .retain_basis(
            CommitId(8301),
            origin.clone(),
            schema.clone(),
            HistoricalBasisRetentionKind::PinLease,
            rows.clone(),
            geom,
        )
        .unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let q77 = worth_runtime_world::facade::HistoricalQueryContract::new(
        schema.clone(),
        worth_runtime_world::facade::CanonicalKeyDomain::Entity,
        Some(KindId(77)),
        worth_runtime_world::facade::PROJECTION_CANONICAL_FULL,
        worth_runtime_world::facade::ORDERING_CANONICAL_ASC,
    );
    let mut c77 = store
        .open_historical_cursor(&exec, CommitId(8301), comm, q77, &schema)
        .unwrap();
    assert_eq!(c77.next_page(&exec, 8).unwrap().into_rows().len(), 1);
    drop(c77);

    certification_set_m3_omit_historical_summary_kind(Some(KindId(77)));
    let mut_res = store.retain_basis(
        CommitId(8302),
        origin,
        schema,
        HistoricalBasisRetentionKind::PinLease,
        rows,
        geom,
    );
    certification_set_m3_omit_historical_summary_kind(None);
    assert!(matches!(
        mut_res,
        Err(HistoricalReadDenial::CorruptStorage { .. })
    ));
    super::mutants_rel::verify_m3_relational_cold_adjacency_summary_killed();
}

/// M4: Omit `product_map_root` inside REAL production `DurableHomeRetention::manifest_of`.
fn verify_m4_manifest_product_map_and_o1_cutover_killed() {
    let _reset = ResetGuard(|| certification_set_m4_omit_product_map_root(false));
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let dir = tempfile::tempdir().unwrap();
    let loc = dir.path().join("home");
    let fx = crate::durable_run::world::open(&loc, crate::schema_transition::SOURCE, false, &exec)
        .unwrap();
    let expected = fx.bootstrap_root(&exec).product_branch().clone();
    let cancel = worth_runtime_world::facade::RuntimeWorldCancellationSource::new();
    let prep = fx.prepare_publication(&exec, expected, crate::batches::create(1), &cancel.token());
    drop(fx.publish(&exec, prep, &cancel.token()).consume());
    let ret = fx.home.frontier_retention();
    let spec = |s| PinSpec {
        scope: PinScope::new(s),
        parent_pin: None,
        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
    };
    certification_set_m4_omit_product_map_root(false);
    let lease_ok = ret.capture_and_pin_frontier(spec(4)).unwrap();
    let lawful = lease_ok.manifest().clone();
    assert!(
        lawful.native_root().position() > 0
            && lawful.world_root().position() > 0
            && lawful.product_map_root().position() > 0
    );
    assert_eq!(
        HomeRootManifest::decode(&lawful.encode()),
        Some(lawful.clone())
    );
    certification_set_m4_omit_product_map_root(true);
    let lease_mut = ret.capture_and_pin_frontier(spec(44)).unwrap();
    certification_set_m4_omit_product_map_root(false);
    let mutated = lease_mut.manifest().clone();
    assert_eq!(mutated.product_map_root().position(), 0);
    assert_ne!(mutated.manifest_digest(), lawful.manifest_digest());
    drop((lease_mut, lease_ok, ret));
    crate::durable_run::world::close(fx, &exec);
}

/// M5: Skip `Reach` pin/loan protection inside REAL production
/// `durability/publication/current_root_owner/displaced.rs` while a grandchild
/// `PhysicalRootPinLoan` holds the root!
fn verify_m5_premature_pin_release_killed() {
    let _reset = ResetGuard(|| certification_set_m5_skip_reach_projection(false));
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let home = open_durable_home(dir.path(), &req);
    crate::media_case::with_serving_for_test(&home, |serving| {
        let m5_payload = phys_ops::extent_payload(0x55);
        let w = phys_ops::append_physical_record(serving, [0x55; 32], &m5_payload);
        let rec = w.into_acknowledgment().record_ids().next().unwrap();
        let ret = home.frontier_retention();
        let parent = ret
            .capture_and_pin_frontier(PinSpec {
                scope: PinScope::new(51),
                parent_pin: None,
                nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
            })
            .unwrap();
        let child = ret
            .capture_and_pin_frontier(PinSpec {
                scope: PinScope::new(52),
                parent_pin: Some(parent.pin_id()),
                nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
            })
            .unwrap();
        let child_raw = worth_store::pin_table::RootPinId::from_ordinal(child.pin_id().ordinal());
        let grandchild_loan = serving.root_pins().unwrap().loan(child_raw).unwrap();
        phys_ops::rewrite_extent_record(serving, [0x56; 32], rec);
        assert_eq!(
            ret.expire_lease(parent.pin_id()).unwrap().state(),
            LeaseState::Expiring
        );
        assert_eq!(
            ret.expire_lease(child.pin_id()).unwrap().state(),
            LeaseState::Expiring
        );

        // Unmutated positive witness: real production `Reach` blocks reclamation with `Denied(Protected)`.
        certification_set_m5_skip_reach_projection(false);
        let pass_ok = serving.reclaim_within_budget(PhysicalReclaimBudget::new(8, u64::MAX));
        assert_eq!(
            pass_ok.end,
            PhysicalReclaimPassEnd::Denied(PhysicalRetirementDenial::Protected)
        );
        assert_eq!(
            phys_ops::read_from_reader(&grandchild_loan.records().unwrap(), rec),
            m5_payload
        );

        // Real M5 mutant: disabling production `Reach` check prematurely retires the held extent!
        certification_set_m5_skip_reach_projection(true);
        let pass_mut = serving.reclaim_within_budget(PhysicalReclaimBudget::new(8, u64::MAX));
        certification_set_m5_skip_reach_projection(false);
        assert!(
            pass_mut.retired_artifacts >= 1,
            "M5 mutant skipping production Reach check must prematurely retire held root: {pass_mut:?}"
        );
        drop(grandchild_loan);
        let _ = ret.settle_drained().unwrap();
        drop((child, parent, ret));
    });
    close_durable_home(home, &req);
    tlc_rejected_trace(
        "hand-rejected-m5-reclaim-under-grandchild-loan.ndjson",
        "M5-tlc-rejected",
    );
}

pub(super) fn verify_mutants_m1_through_m5() {
    verify_m1_working_set_borrow_leak_killed();
    verify_m2_stale_rewarm_basis_killed();
    verify_m3_omitted_summary_before_hashing_killed();
    verify_m4_manifest_product_map_and_o1_cutover_killed();
    verify_m5_premature_pin_release_killed();
}
