//! The Lean models' conformance vectors, replayed against production.
//!
//! Each Lean file proves its theorems about a model and proves the model
//! produces a recorded vector; these tests parse the same vector out of the
//! Lean source and require the production store to produce it too.

use std::io::Write;

use worth_store::{
    BlobId, Durability, RamDisk, ReclaimLimits, StorageBudgetEnvelope, StorageRequest,
    StorageUsage, Store,
};

use crate::{config, open_ram};

const BUDGET: &str = include_str!("../../../../proofs/lean/store/StoreBudgetEnvelope.lean");
const RECEIPT: &str = include_str!("../../../../proofs/lean/store/SealedWalReceipt.lean");
const RECLAIM: &str = include_str!("../../../../proofs/lean/store/ReclamationSafety.lean");
const RECOVERY_TRACE: &str =
    include_str!("../../../../proofs/quint/store/recovery.itf.json");

/// The numbers of the list the Lean file defines as `name` (`#[..]` or `[..]`).
fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
    let start = lean
        .find(&format!("def {name} "))
        .expect("the Lean file defines the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

#[test]
fn envelope_admission_matches_the_lean_vector() {
    let vector = lean_vector(BUDGET, "admitsVector");
    assert_eq!(vector.len() % 11, 0);
    for row in vector.chunks(11) {
        let envelope = StorageBudgetEnvelope::new(row[0], row[1], row[2], row[3])
            .expect("rows use valid envelopes");
        let usage = StorageUsage {
            resident: row[4],
            pinned: row[5],
            dirty: row[6],
            wal_tail: row[7],
        };
        let request = match row[8] {
            0 => StorageRequest::Resident(row[9]),
            1 => StorageRequest::Pin(row[9]),
            2 => StorageRequest::Dirty(row[9]),
            _ => StorageRequest::WalTail(row[9]),
        };
        assert_eq!(
            envelope.admits(&usage, request),
            row[10] == 1,
            "row {row:?}"
        );
    }
}

#[test]
fn envelope_validity_matches_the_lean_vector() {
    let vector = lean_vector(BUDGET, "validVector");
    for row in vector.chunks(5) {
        let built = StorageBudgetEnvelope::new(row[0], row[1], row[2], row[3]);
        assert_eq!(built.is_ok(), row[4] == 1, "row {row:?}");
    }
}

/// What one public operation returned: a commit's `(epoch, lsn)` and the
/// durable receipts so far, or a reopen's `(epoch, recovered records)`.
struct Observed {
    op: &'static str,
    epoch: u64,
    lsn: u64,
    receipts: u64,
}

/// Runs `ops` (0: `MemoryOnly`, 1: `StrictFullSync`, 2: power loss and
/// reopen) on a real store, after the first open.
fn observe(ops: &[u64]) -> Vec<Observed> {
    let disk = RamDisk::new();
    let (mut store, _) = open_ram(&disk, config(1));
    let mut seen = vec![Observed {
        op: "open",
        epoch: 1,
        lsn: 0,
        receipts: 0,
    }];
    let mut receipts = 0;
    for &op in ops {
        if op >= 2 {
            drop(store);
            disk.crash();
            let (reopened, recovery) = open_ram(&disk, config(1));
            let epoch = u64::from(reopened.epoch().get());
            seen.push(Observed {
                op: "reopen",
                epoch,
                lsn: recovery.records().len() as u64,
                receipts,
            });
            store = reopened;
            continue;
        }
        let tier = if op == 0 {
            Durability::MemoryOnly
        } else {
            Durability::StrictFullSync
        };
        let commit = store.commit(b"record", tier, ()).unwrap();
        let (epoch, lsn) = (u64::from(commit.stamp().epoch().get()), commit.lsn().get());
        receipts += u64::from(commit.durable().is_some());
        seen.push(Observed {
            op: if op == 0 { "memory" } else { "strict" },
            epoch,
            lsn,
            receipts,
        });
    }
    seen
}

#[test]
fn commit_and_reopen_stamps_match_the_sealed_receipt_trace() {
    let ops = lean_vector(RECEIPT, "traceOps");
    let produced: Vec<u64> = observe(&ops)[1..]
        .iter()
        .flat_map(|seen| [seen.epoch, seen.lsn])
        .collect();
    assert_eq!(produced, lean_vector(RECEIPT, "traceVector"));
}

/// The ITF trace `DoubleCrashRecoveryTrace.qnt` replays, one state per line.
fn itf(observed: &[Observed]) -> String {
    let number = |n: u64| format!("{{\"#bigint\":\"{n}\"}}");
    let states: Vec<String> = observed
        .iter()
        .enumerate()
        .map(|(index, seen)| {
            format!(
                "{{\"#meta\":{{\"index\":{index}}},\"op\":\"{}\",\"epoch\":{},\"lsn\":{},\"receipts\":{}}}",
                seen.op,
                number(seen.epoch),
                number(seen.lsn),
                number(seen.receipts)
            )
        })
        .collect();
    format!(
        "{{\"#meta\":{{\"format\":\"ITF\",\"source\":\"crates/worth-store/tests/suite/formal_vectors.rs\"}},\n\"vars\":[\"op\",\"epoch\",\"lsn\",\"receipts\"],\n\"states\":[\n{}\n]}}\n",
        states.join(",\n")
    )
}

/// The recorded ITF trace is what the store does today, so replaying it
/// through the Quint model checks the model against the real store.
#[test]
fn the_recorded_recovery_trace_is_what_the_store_produces() {
    let produced = itf(&observe(&lean_vector(RECEIPT, "traceOps")));
    assert_eq!(
        RECOVERY_TRACE, produced,
        "proofs/quint/store/recovery.itf.json is stale; it should read:\n{produced}"
    );
}

/// One reclamation scenario: blobs `(live, young, chunks)`, lease chunk
/// lists, an artifact budget and the expected report.
struct Scenario {
    blobs: Vec<(bool, bool, Vec<u64>)>,
    leases: Vec<Vec<u64>>,
    limit: u64,
    expected: [u64; 3],
}

/// Reads the flat scenario encoding front to back.
struct Cursor<'a>(std::slice::Iter<'a, u64>);

impl Cursor<'_> {
    fn next(&mut self) -> u64 {
        *self.0.next().expect("a complete scenario")
    }

    fn list(&mut self) -> Vec<u64> {
        let count = self.next();
        (0..count).map(|_| self.next()).collect()
    }
}

fn scenarios(flat: &[u64]) -> Vec<Scenario> {
    let mut cursor = Cursor(flat.iter());
    let mut found = Vec::new();
    while cursor.0.len() > 0 {
        let blobs = (0..cursor.next())
            .map(|_| {
                let (live, young) = (cursor.next() == 1, cursor.next() == 1);
                (live, young, cursor.list())
            })
            .collect();
        let leases = (0..cursor.next()).map(|_| cursor.list()).collect();
        let limit = cursor.next();
        found.push(Scenario {
            blobs,
            leases,
            limit,
            expected: [cursor.next(), cursor.next(), cursor.next()],
        });
    }
    found
}

/// A full chunk whose content names chunk `id`.
fn chunk(id: u64) -> Vec<u8> {
    vec![id as u8; 64 << 10]
}

fn replay(scenario: &Scenario) -> [u64; 3] {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let blobs = store.blobs();
    let mut live: Vec<BlobId> = Vec::new();
    let put = |chunks: &[u64]| {
        blobs
            .put(&chunks.iter().flat_map(|&id| chunk(id)).collect::<Vec<u8>>())
            .unwrap()
    };
    for (is_live, _, chunks) in scenario.blobs.iter().filter(|blob| !blob.1) {
        let blob = put(chunks);
        if *is_live {
            live.push(blob);
        }
    }
    store.checkpoint(&[], store.last_lsn()).unwrap();
    for (is_live, _, chunks) in scenario.blobs.iter().filter(|blob| blob.1) {
        let blob = put(chunks);
        if *is_live {
            live.push(blob);
        }
    }
    for lease in &scenario.leases {
        let mut writer = blobs.writer().unwrap();
        for &id in lease {
            writer.write_all(&chunk(id)).unwrap();
        }
    }
    let report = blobs
        .reclaim_within_budget(&live, ReclaimLimits::new(scenario.limit, u64::MAX))
        .unwrap();
    drop::<Store>(store);
    [
        report.objects_removed,
        report.chunks_removed,
        u64::from(report.more_remaining),
    ]
}

#[test]
fn blob_collection_matches_the_reclamation_safety_scenarios() {
    let found = scenarios(&lean_vector(RECLAIM, "scenarioVector"));
    assert_eq!(found.len(), 4);
    for (index, scenario) in found.iter().enumerate() {
        assert_eq!(
            replay(scenario),
            scenario.expected,
            "scenario {}",
            index + 1
        );
    }
}
