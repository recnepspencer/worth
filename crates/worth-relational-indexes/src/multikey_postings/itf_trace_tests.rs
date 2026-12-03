//! Quint ITF trace emission court for Issue #610 (`ManagedMultikeyIndexTrace.qnt`).
//!
//! Exercises the real Rust `MultikeyPostingIndex`, `probe_and`/`probe_or`/`probe_range`,
//! `top_k_bm25`, `seal_persisted_pages`, and `reopen_persisted_pages` implementations and
//! emits a Quint ITF trace to `$WORTH_DST_TRACE_DIR/managed_multikey_index_real_court.itf.json`
//! when `WORTH_DST_TRACE_DIR` is set.
//!
//! Verify trace fidelity with:
//! ```text
//! WORTH_DST_TRACE_DIR=/tmp/worth_610_itf cargo test -j 4 -p worth-relational-indexes --lib \
//!   -- managed_multikey_index_emits_quint_itf_trace --nocapture
//! python3 tools/quint/run_quint.py trace \
//!   specs/quint/managed_multikey_index/ManagedMultikeyIndexTrace.qnt \
//!   /tmp/worth_610_itf/managed_multikey_index_real_court.itf.json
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

#[derive(Clone)]
struct PinCustody {
    captured_root: Option<MultikeyPostingIndex<u32, u64>>,
    expected_rows: BTreeMap<u64, RowEntry>,
}

struct TraceRow {
    took: &'static str,
    row: u64,
    k1: u32,
    tf1: u64,
    k2: u32,
    tf2: u64,
    two_keys: bool,
    doc_len: u64,
    authorized: bool,
    allow_cold_build: bool,
    pin_id: usize,
    block: usize,
    query_keys: Vec<u32>,
    top_k: usize,
    probe_kind: &'static str,
    expected_basis: u64,
    lifecycle_status: &'static str,
    top_k_result: Vec<ScoredRow<u64>>,
    probe_result: Vec<u64>,
    pinned_read_result: &'static str,
}

fn default_row(
    took: &'static str,
    basis: u64,
    lifecycle: &'static str,
    last_top_k: &[ScoredRow<u64>],
    last_probe: &[u64],
    last_pin: &'static str,
) -> TraceRow {
    TraceRow {
        took,
        row: 1,
        k1: 1,
        tf1: 1,
        k2: 1,
        tf2: 1,
        two_keys: false,
        doc_len: 4,
        authorized: true,
        allow_cold_build: false,
        pin_id: 0,
        block: 0,
        query_keys: vec![],
        top_k: 1,
        probe_kind: "and",
        expected_basis: basis,
        lifecycle_status: lifecycle,
        top_k_result: last_top_k.to_vec(),
        probe_result: last_probe.to_vec(),
        pinned_read_result: last_pin,
    }
}

fn format_itf(rows: &[TraceRow]) -> String {
    let mut out = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\", \"description\": \"Issue #610 real Rust MultikeyPostingIndex court trace\" },\n  \"vars\": [\"took\",\"row\",\"k1\",\"tf1\",\"k2\",\"tf2\",\"twoKeys\",\"docLen\",\"authorized\",\"allowColdBuild\",\"pinId\",\"block\",\"queryKeys\",\"topK\",\"probeKind\",\"expectedBasis\",\"lifecycleStatus\",\"topKResult\",\"probeResult\",\"pinnedReadResult\"],\n  \"states\": [\n",
    );
    for (idx, r) in rows.iter().enumerate() {
        let qk: Vec<String> = r.query_keys.iter().map(|k| format!("{{\"#bigint\":\"{k}\"}}")).collect();
        let pr: Vec<String> = r.probe_result.iter().map(|id| format!("{{\"#bigint\":\"{id}\"}}")).collect();
        let tk: Vec<String> = r
            .top_k_result
            .iter()
            .map(|h| {
                format!(
                    "{{\"row\":{{\"#bigint\":\"{}\"}},\"score\":{{\"#bigint\":\"{}\"}}}}",
                    h.row_id, h.score
                )
            })
            .collect();
        let comma = if idx + 1 < rows.len() { "," } else { "" };
        out.push_str(&format!(
            "    {{\"#meta\":{{\"index\":{idx}}},\"took\":\"{}\",\"row\":{{\"#bigint\":\"{}\"}},\"k1\":{{\"#bigint\":\"{}\"}},\"tf1\":{{\"#bigint\":\"{}\"}},\"k2\":{{\"#bigint\":\"{}\"}},\"tf2\":{{\"#bigint\":\"{}\"}},\"twoKeys\":{},\"docLen\":{{\"#bigint\":\"{}\"}},\"authorized\":{},\"allowColdBuild\":{},\"pinId\":{{\"#bigint\":\"{}\"}},\"block\":{{\"#bigint\":\"{}\"}},\"queryKeys\":{{\"#set\":[{}]}},\"topK\":{{\"#bigint\":\"{}\"}},\"probeKind\":\"{}\",\"expectedBasis\":{{\"#bigint\":\"{}\"}},\"lifecycleStatus\":\"{}\",\"topKResult\":[{}],\"probeResult\":{{\"#set\":[{}]}},\"pinnedReadResult\":\"{}\"}}{comma}\n",
            r.took,
            r.row,
            r.k1,
            r.tf1,
            r.k2,
            r.tf2,
            r.two_keys,
            r.doc_len,
            r.authorized,
            r.allow_cold_build,
            r.pin_id,
            r.block,
            qk.join(","),
            r.top_k,
            r.probe_kind,
            r.expected_basis,
            r.lifecycle_status,
            tk.join(","),
            pr.join(","),
            r.pinned_read_result
        ));
    }
    out.push_str("  ]\n}\n");
    out
}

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

    let mut trace: Vec<TraceRow> = Vec::new();
    trace.push(default_row("init", basis, lifecycle, &last_top_k, &last_probe, last_pin));

    // Step 1: insertRow(1, k1=1, tf1=4, k2=2, tf2=2, twoKeys=true, docLen=4, authorized=true)
    {
        let next = RowEntry { raw_emit: vec![(1, 4), (2, 2)], doc_len: 4, authorized: true };
        index.apply_row_delta(1, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 1,
            before_postings: None,
            after_postings: Some((vec![(1, 4), (2, 2)], 4)),
        });
        table.insert(1, next);
        let mut r = default_row("insertRow", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.row = 1; r.k1 = 1; r.tf1 = 4; r.k2 = 2; r.tf2 = 2; r.two_keys = true; r.doc_len = 4; r.authorized = true;
        trace.push(r);
    }

    // Step 2: insertRow(3, k1=1, tf1=1, k2=3, tf2=2, twoKeys=true, docLen=50, authorized=true)
    {
        let next = RowEntry { raw_emit: vec![(1, 1), (3, 2)], doc_len: 50, authorized: true };
        index.apply_row_delta(3, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 3,
            before_postings: None,
            after_postings: Some((vec![(1, 1), (3, 2)], 50)),
        });
        table.insert(3, next);
        let mut r = default_row("insertRow", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.row = 3; r.k1 = 1; r.tf1 = 1; r.k2 = 3; r.tf2 = 2; r.two_keys = true; r.doc_len = 50; r.authorized = true;
        trace.push(r);
    }

    // Step 3: insertRow(2, k1=1, tf1=4, docLen=4, authorized=false)
    {
        let next = RowEntry { raw_emit: vec![(1, 4)], doc_len: 4, authorized: false };
        index.apply_row_delta(2, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 2,
            before_postings: None,
            after_postings: None,
        });
        table.insert(2, next);
        let mut r = default_row("insertRow", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.row = 2; r.k1 = 1; r.tf1 = 4; r.k2 = 1; r.tf2 = 1; r.two_keys = false; r.doc_len = 4; r.authorized = false;
        trace.push(r);
    }

    // Step 4: runProbeQuery("and", 1, 2) -> {1}
    {
        last_probe = probe_and(&index, &[1, 2]);
        assert_eq!(last_probe, vec![1]);
        let mut r = default_row("runProbeQuery", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.probe_kind = "and"; r.k1 = 1; r.k2 = 2;
        trace.push(r);
    }

    // Step 5: runTopKQuery({1, 2}, k=1) -> top hit is row 1
    {
        let res = top_k_bm25(&index, &[1, 2], 1, |_| true);
        last_top_k = res.hits;
        assert_eq!(last_top_k.len(), 1);
        assert_eq!(last_top_k[0].row_id, 1);
        let mut r = default_row("runTopKQuery", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.query_keys = vec![1, 2]; r.top_k = 1;
        trace.push(r);
    }

    // Step 6: pinSnapshot (pinId = 0) captures immutable root at basis 3
    {
        pins.push(PinCustody { captured_root: Some(index.clone()), expected_rows: table.clone() });
        trace.push(default_row("pinSnapshot", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 7: updateRow(1, k1=3, tf1=4, twoKeys=false, docLen=20, authorized=true)
    {
        let prev = table.get(&1).cloned();
        let next = RowEntry { raw_emit: vec![(3, 4)], doc_len: 20, authorized: true };
        index.apply_row_delta(1, auth_before(prev.as_ref()), auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 1,
            before_postings: prev.as_ref().and_then(|e| e.authorized.then_some(e.raw_emit.clone())),
            after_postings: Some((vec![(3, 4)], 20)),
        });
        table.insert(1, next);
        let mut r = default_row("updateRow", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.row = 1; r.k1 = 3; r.tf1 = 4; r.k2 = 1; r.tf2 = 1; r.two_keys = false; r.doc_len = 20; r.authorized = true;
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
        let mut r = default_row("readAtPinnedSnapshot", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.pin_id = 1; r.authorized = true; r.allow_cold_build = false;
        trace.push(r);
    }

    // Step 9: ckptWriteSealedPages at basis 4
    {
        let stamp = PersistedMultikeyIndexStamp {
            basis_version: basis,
            branch_incarnation: incarnation,
            domain_identity: "domain.610".to_owned(),
            domain_version,
        };
        staged = Some(seal_persisted_pages(&index, stamp).expect("seal"));
        trace.push(default_row("ckptWriteSealedPages", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 10: ckptPublishDataRoot
    {
        durable_data_basis = basis;
        let _ = durable_data_basis;
        trace.push(default_row("ckptPublishDataRoot", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 11: ckptPublishIndexRoot
    {
        durable_index_root = staged.take();
        trace.push(default_row("ckptPublishIndexRoot", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 12: insertRow(4, k1=2, tf1=2, twoKeys=false, docLen=20, authorized=true) at basis 5
    {
        let next = RowEntry { raw_emit: vec![(2, 2)], doc_len: 20, authorized: true };
        index.apply_row_delta(4, None, auth_after(Some(&next)));
        basis += 1;
        wal.push(WalRowDelta {
            basis_version: basis,
            row_id: 4,
            before_postings: None,
            after_postings: Some((vec![(2, 2)], 20)),
        });
        table.insert(4, next);
        let mut r = default_row("insertRow", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.row = 4; r.k1 = 2; r.tf1 = 2; r.k2 = 1; r.tf2 = 1; r.two_keys = false; r.doc_len = 20; r.authorized = true;
        trace.push(r);
    }

    // Step 13: ckptPublishDataRoot at basis 5 (index root stays at basis 4 -> WAL catch-up)
    {
        durable_data_basis = basis;
        trace.push(default_row("ckptPublishDataRoot", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 14: crashAndReopen -> Ready via WAL delta replay (basis 4 -> basis 5)
    {
        let root = durable_index_root.as_ref().expect("durable root");
        let ctx = AuthorityReopenContext {
            authoritative_data_basis: durable_data_basis,
            expected_incarnation: incarnation,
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
        trace.push(default_row("crashAndReopen", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 15: bumpDomainVersion (1 -> 2)
    {
        domain_version += 1;
        trace.push(default_row("bumpDomainVersion", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 16: crashAndReopen -> fail-closed Rebuilding (Arch Law 18) on domain version mismatch
    {
        let root = durable_index_root.as_ref().expect("durable root");
        let ctx = AuthorityReopenContext {
            authoritative_data_basis: durable_data_basis,
            expected_incarnation: incarnation,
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
        trace.push(default_row("crashAndReopen", basis, lifecycle, &last_top_k, &last_probe, last_pin));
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
        trace.push(default_row("rebuildFromAuthority", basis, lifecycle, &last_top_k, &last_probe, last_pin));
    }

    // Step 18: runProbeQuery("range", 1, 3) -> {1, 3, 4}
    {
        last_probe = probe_range(&index, Bound::Included(&1), Bound::Included(&3));
        assert_eq!(last_probe, vec![1, 3, 4]);
        let mut r = default_row("runProbeQuery", basis, lifecycle, &last_top_k, &last_probe, last_pin);
        r.probe_kind = "range"; r.k1 = 1; r.k2 = 3;
        trace.push(r);
    }

    if let Ok(dir) = std::env::var("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create trace dir");
        let path = dir.join("managed_multikey_index_real_court.itf.json");
        std::fs::write(&path, format_itf(&trace)).expect("write ITF trace");
    }
}
