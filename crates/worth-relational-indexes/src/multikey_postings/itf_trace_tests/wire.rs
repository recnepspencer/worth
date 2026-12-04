//! Serialize model trace states using Quint ITF integers and sets.
use super::ScoredRow;

pub(super) struct TraceRow {
    pub(super) took: &'static str,
    pub(super) row: u64,
    pub(super) k1: u32,
    pub(super) tf1: u64,
    pub(super) k2: u32,
    pub(super) tf2: u64,
    pub(super) two_keys: bool,
    pub(super) doc_len: u64,
    pub(super) authorized: bool,
    pub(super) allow_cold_build: bool,
    pub(super) pin_id: usize,
    pub(super) block: usize,
    pub(super) query_keys: Vec<u32>,
    pub(super) top_k: usize,
    pub(super) probe_kind: &'static str,
    pub(super) expected_basis: u64,
    pub(super) lifecycle_status: &'static str,
    pub(super) top_k_result: Vec<ScoredRow<u64>>,
    pub(super) probe_result: Vec<u64>,
    pub(super) pinned_read_result: &'static str,
}

pub(super) fn default_row(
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

pub(super) fn format_itf(rows: &[TraceRow]) -> String {
    let mut out = String::from(
        "{\n  \"#meta\": { \"format\": \"ITF\", \"description\": \"Managed posting index trace\" },\n  \"vars\": [\"took\",\"row\",\"k1\",\"tf1\",\"k2\",\"tf2\",\"twoKeys\",\"docLen\",\"authorized\",\"allowColdBuild\",\"pinId\",\"block\",\"queryKeys\",\"topK\",\"probeKind\",\"expectedBasis\",\"lifecycleStatus\",\"topKResult\",\"probeResult\",\"pinnedReadResult\"],\n  \"states\": [\n",
    );
    for (idx, r) in rows.iter().enumerate() {
        let qk: Vec<String> = r
            .query_keys
            .iter()
            .map(|k| format!("{{\"#bigint\":\"{k}\"}}"))
            .collect();
        let pr: Vec<String> = r
            .probe_result
            .iter()
            .map(|id| format!("{{\"#bigint\":\"{id}\"}}"))
            .collect();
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
