//! Quint ITF trace for posting snapshots, probes, and checkpoint replay.
//!
//! Exercises the real Rust `MultikeyPostingIndex`, `probe_and`/`probe_or`/`probe_range`,
//! `top_k_bm25`, `seal_persisted_pages`, and `reopen_persisted_pages` implementations and
//! emits a Quint ITF trace to `$WORTH_DST_TRACE_DIR/managed_multikey_index_real_court.itf.json`
//! when `WORTH_DST_TRACE_DIR` is set.
//!
//! Verify trace fidelity with:
//! ```text
//! WORTH_DST_TRACE_DIR=target/posting-traces cargo nextest run -j 4 -p worth-relational-indexes \
//!   -E "test(managed_multikey_index_emits_quint_itf_trace)"
//! python3 tools/quint/run_quint.py trace \
//!   specs/quint/managed_multikey_index/ManagedMultikeyIndexTrace.qnt \
//!   target/posting-traces/managed_multikey_index_real_court.itf.json
//! ```
use super::*;
use std::collections::BTreeMap;
use std::ops::Bound;

#[derive(Clone)]
struct RowEntry {
    raw_emit: Vec<(u32, u64)>,
    doc_len: u64,
    authorized: bool,
}

struct PinCustody {
    captured_root: Option<MultikeyPostingIndex<u32, u64>>,
    expected_rows: BTreeMap<u64, RowEntry>,
}

mod wire;
use wire::{default_row, format_itf, TraceRow};

fn auth_before(entry: Option<&RowEntry>) -> Option<&[(u32, u64)]> {
    entry.and_then(|e| e.authorized.then_some(e.raw_emit.as_slice()))
}

fn auth_after(entry: Option<&RowEntry>) -> Option<(&[(u32, u64)], u64)> {
    entry.and_then(|e| e.authorized.then_some((e.raw_emit.as_slice(), e.doc_len)))
}

#[test]
fn managed_multikey_index_emits_quint_itf_trace() {
    let mut index: MultikeyPostingIndex<u32, u64> = MultikeyPostingIndex::new();
    let mut table: BTreeMap<u64, RowEntry> = BTreeMap::new();
    let mut basis: u64 = 0;
    let mut lifecycle: &'static str = "Ready";
    let mut incarnation: u64 = 1;
    let mut domain_version: u32 = 1;
    let mut durable_data_basis: u64;
    let mut staged: Option<PersistedMultikeyIndexRoot<u32, u64>>;
    let durable_index_root: Option<PersistedMultikeyIndexRoot<u32, u64>>;
    let mut wal: Vec<WalRowDelta<u32, u64>> = Vec::new();
    let mut pins: Vec<PinCustody> = Vec::new();
    let mut last_top_k: Vec<ScoredRow<u64>> = Vec::new();
    let mut last_probe: Vec<u64> = Vec::new();
    let mut last_pin: &'static str = "none";

    macro_rules! trace_row {
        ($action:literal) => {
            default_row(
                $action,
                basis,
                lifecycle,
                &last_top_k,
                &last_probe,
                last_pin,
            )
        };
    }

    let mut trace: Vec<TraceRow> = Vec::new();
    trace.push(trace_row!("init"));

    // Step 1: insertRow(1, k1=1, tf1=4, k2=2, tf2=2, twoKeys=true, docLen=4, authorized=true)
    {
        let next = RowEntry {
            raw_emit: vec![(1, 4), (2, 2)],
            doc_len: 4,
            authorized: true,
        };
        index.apply_row_delta(1, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 1,
            before_postings: None,
            after_postings: Some((vec![(1, 4), (2, 2)], 4)),
        });
        table.insert(1, next);
        let mut r = trace_row!("insertRow");
        r.row = 1;
        r.k1 = 1;
        r.tf1 = 4;
        r.k2 = 2;
        r.tf2 = 2;
        r.two_keys = true;
        r.doc_len = 4;
        r.authorized = true;
        trace.push(r);
    }

    // Step 2: insertRow(3, k1=1, tf1=1, k2=3, tf2=2, twoKeys=true, docLen=50, authorized=true)
    {
        let next = RowEntry {
            raw_emit: vec![(1, 1), (3, 2)],
            doc_len: 50,
            authorized: true,
        };
        index.apply_row_delta(3, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 3,
            before_postings: None,
            after_postings: Some((vec![(1, 1), (3, 2)], 50)),
        });
        table.insert(3, next);
        let mut r = trace_row!("insertRow");
        r.row = 3;
        r.k1 = 1;
        r.tf1 = 1;
        r.k2 = 3;
        r.tf2 = 2;
        r.two_keys = true;
        r.doc_len = 50;
        r.authorized = true;
        trace.push(r);
    }

    // Step 3: insertRow(2, k1=1, tf1=4, docLen=4, authorized=false)
    {
        let next = RowEntry {
            raw_emit: vec![(1, 4)],
            doc_len: 4,
            authorized: false,
        };
        index.apply_row_delta(2, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 2,
            before_postings: None,
            after_postings: None,
        });
        table.insert(2, next);
        let mut r = trace_row!("insertRow");
        r.row = 2;
        r.k1 = 1;
        r.tf1 = 4;
        r.k2 = 1;
        r.tf2 = 1;
        r.two_keys = false;
        r.doc_len = 4;
        r.authorized = false;
        trace.push(r);
    }

    // Step 4: runProbeQuery("and", 1, 2) -> {1}
    {
        last_probe = probe_and(&index, &[1, 2]);
        assert_eq!(last_probe, vec![1]);
        let mut r = trace_row!("runProbeQuery");
        r.probe_kind = "and";
        r.k1 = 1;
        r.k2 = 2;
        trace.push(r);
    }

    // Step 5: runTopKQuery({1, 2}, k=1) -> top hit is row 1
    {
        let res = top_k_bm25(&index, &[1, 2], 1, |_| Ok::<_, ()>(())).unwrap();
        last_top_k = res.hits;
        assert_eq!(last_top_k.len(), 1);
        assert_eq!(last_top_k[0].row_id, 1);
        let mut r = trace_row!("runTopKQuery");
        r.query_keys = vec![1, 2];
        r.top_k = 1;
        trace.push(r);
    }

    // Step 6: pinSnapshot (pinId = 0) captures immutable root at basis 3
    {
        pins.push(PinCustody {
            captured_root: Some(index.edit()),
            expected_rows: table.clone(),
        });
        trace.push(trace_row!("pinSnapshot"));
    }

    // Step 7: updateRow(1, k1=3, tf1=4, twoKeys=false, docLen=20, authorized=true)
    {
        let prev = table.get(&1).cloned();
        let next = RowEntry {
            raw_emit: vec![(3, 4)],
            doc_len: 20,
            authorized: true,
        };
        index.apply_row_delta(1, auth_before(prev.as_ref()), auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 1,
            before_postings: prev
                .as_ref()
                .and_then(|e| e.authorized.then_some(e.raw_emit.clone())),
            after_postings: Some((vec![(3, 4)], 20)),
        });
        table.insert(1, next);
        let mut r = trace_row!("updateRow");
        r.row = 1;
        r.k1 = 3;
        r.tf1 = 4;
        r.k2 = 1;
        r.tf2 = 1;
        r.two_keys = false;
        r.doc_len = 20;
        r.authorized = true;
        trace.push(r);
    }

    // Step 8: readAtPinnedSnapshot(pinId=0, authorized=true, allowColdBuild=false)
    {
        let pin = &pins[0];
        let pinned_root = pin.captured_root.as_ref().expect("captured root");
        let expected = MultikeyPostingIndex::rebuild(
            pin.expected_rows
                .iter()
                .filter(|(_, e)| e.authorized)
                .map(|(r, e)| (*r, e.raw_emit.as_slice(), e.doc_len)),
        );
        assert_eq!(pinned_root, &expected);
        last_pin = "hit_mem_root";
        let mut r = trace_row!("readAtPinnedSnapshot");
        r.pin_id = 1;
        r.authorized = true;
        r.allow_cold_build = false;
        trace.push(r);
    }

    // Step 9: ckptWriteSealedPages at basis 4
    {
        let stamp = PersistedMultikeyIndexStamp {
            basis_version: basis,
            branch_incarnation: incarnation,
            branch_lineage: [1; 32],
            domain_identity: "domain.610".to_owned(),
            domain_version,
        };
        staged = Some(seal_persisted_pages(&index, stamp).expect("seal"));
        trace.push(trace_row!("ckptWriteSealedPages"));
    }

    // Step 10: ckptPublishDataRoot
    {
        durable_data_basis = basis;
        let _ = durable_data_basis;
        trace.push(trace_row!("ckptPublishDataRoot"));
    }

    // Step 11: ckptPublishIndexRoot
    {
        durable_index_root = staged.take();
        trace.push(trace_row!("ckptPublishIndexRoot"));
    }

    // Step 12: insertRow(4, k1=2, tf1=2, twoKeys=false, docLen=20, authorized=true) at basis 5
    {
        let next = RowEntry {
            raw_emit: vec![(2, 2)],
            doc_len: 20,
            authorized: true,
        };
        index.apply_row_delta(4, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 4,
            before_postings: None,
            after_postings: Some((vec![(2, 2)], 20)),
        });
        table.insert(4, next);
        let mut r = trace_row!("insertRow");
        r.row = 4;
        r.k1 = 2;
        r.tf1 = 2;
        r.k2 = 1;
        r.tf2 = 1;
        r.two_keys = false;
        r.doc_len = 20;
        r.authorized = true;
        trace.push(r);
    }

    // Step 13: ckptPublishDataRoot at basis 5 (index root stays at basis 4 -> WAL catch-up)
    {
        durable_data_basis = basis;
        trace.push(trace_row!("ckptPublishDataRoot"));
    }

    // Step 14: crashAndReopen -> Ready via WAL delta replay (basis 4 -> basis 5)
    {
        let root = durable_index_root.as_ref().expect("durable root");
        let ctx = AuthorityReopenContext {
            authoritative_data_basis: durable_data_basis,
            expected_incarnation: incarnation,
            expected_lineage: [1; 32],
            expected_domain_identity: "domain.610".to_owned(),
            expected_domain_version: domain_version,
        };
        match reopen_persisted_pages(&ctx, Some(root), &wal) {
            PersistedIndexReopenOutcome::Ready(reopened) => {
                assert_eq!(reopened, index);
                assert_eq!(probe_exact(&reopened, &2), vec![4]);
                lifecycle = "Ready";
            }
            other => panic!("expected Ready via WAL catch-up, got {other:?}"),
        }
        pins.clear();
        trace.push(trace_row!("crashAndReopen"));
    }

    // Step 15: bumpDomainVersion (1 -> 2)
    {
        domain_version += 1;
        trace.push(trace_row!("bumpDomainVersion"));
    }

    // Step 16: crashAndReopen -> fail-closed Rebuilding (Arch Law 18) on domain version mismatch
    {
        let root = durable_index_root.as_ref().expect("durable root");
        let ctx = AuthorityReopenContext {
            authoritative_data_basis: durable_data_basis,
            expected_incarnation: incarnation,
            expected_lineage: [1; 32],
            expected_domain_identity: "domain.610".to_owned(),
            expected_domain_version: domain_version,
        };
        assert_eq!(
            reopen_persisted_pages(&ctx, Some(root), &wal),
            PersistedIndexReopenOutcome::Rebuilding
        );
        lifecycle = "Rebuilding";
        incarnation += 1;
        let _ = incarnation;
        trace.push(trace_row!("crashAndReopen"));
    }

    // Step 17: rebuildFromAuthority -> Ready
    {
        index = MultikeyPostingIndex::rebuild(
            table
                .iter()
                .filter(|(_, e)| e.authorized)
                .map(|(r, e)| (*r, e.raw_emit.as_slice(), e.doc_len)),
        );
        lifecycle = "Ready";
        trace.push(trace_row!("rebuildFromAuthority"));
    }

    // Step 18: runProbeQuery("range", 1, 3) -> {1, 3, 4}
    {
        last_probe = probe_range(&index, Bound::Included(&1), Bound::Included(&3));
        assert_eq!(last_probe, vec![1, 3, 4]);
        let mut r = trace_row!("runProbeQuery");
        r.probe_kind = "range";
        r.k1 = 1;
        r.k2 = 3;
        trace.push(r);
    }

    if let Ok(dir) = std::env::var("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create trace dir");
        let path = dir.join("managed_multikey_index_real_court.itf.json");
        std::fs::write(&path, format_itf(&trace)).expect("write ITF trace");
    }
}
