//! `chunked_wal.itf.json`: the sealed-receipt chunked run (strict and memory
//! commits, strict chunked commits, power losses, and chunked commits cut by a
//! process exit) as `ChunkedWalTrace` in `DoubleCrashRecoveryTrace.qnt`
//! replays it through the recovery model, with the whole frames on disk the
//! model's wire ends must count.

use super::{int, itf, same_as_committed};
use crate::suite::formal_vectors::chunked::replay;

const CHUNKED_TRACE: &str = include_str!("../../../../../proofs/quint/store/chunked_wal.itf.json");
const RECEIPT: &str = include_str!("../../../../../proofs/lean/store/SealedWalReceipt.lean");

#[test]
fn chunked_wal_trace_matches_the_committed_model_trace() {
    let ops = crate::suite::formal_vectors::lean_vector(RECEIPT, "chunkedTraceOps");
    let mut states = vec![vec![
        ("op", "\"open\"".to_owned()),
        ("epoch", int(1)),
        ("lsn", int(0)),
        ("receipts", int(0)),
        ("frames", int(0)),
    ]];
    for step in replay(&ops) {
        states.push(vec![
            ("op", format!("\"{}\"", step.op)),
            ("epoch", int(step.epoch)),
            ("lsn", int(step.lsn)),
            ("receipts", int(step.receipts)),
            ("frames", int(step.frames)),
        ]);
    }
    assert!(states.iter().any(|s| s[0].1 == "\"torn\""));
    same_as_committed(
        "chunked_wal.itf.json",
        CHUNKED_TRACE,
        &itf("quint_traces/chunked", &states),
    );
}
