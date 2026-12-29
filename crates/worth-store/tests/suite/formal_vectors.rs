//! The Lean models' conformance vectors, replayed against production.
//!
//! Each Lean file proves its theorems about a model and proves the model
//! produces a recorded vector; these tests parse the same vector out of the
//! Lean source and require the production store to produce it too.

pub(super) mod chunked;
mod deferred;

use std::io::Write;

use worth_store::{
    crc32c, BlobId, Commit, Durability, Error, Lsn, RamDisk, RamMedia, ReclaimLimits,
    StorageBudgetEnvelope, StorageRequest, StorageUsage, Store,
};

use crate::{config, open_ram};

const BUDGET: &str = include_str!("../../../../proofs/lean/store/StoreBudgetEnvelope.lean");
const RECEIPT: &str = include_str!("../../../../proofs/lean/store/SealedWalReceipt.lean");
const RECLAIM: &str = include_str!("../../../../proofs/lean/store/ReclamationSafety.lean");
const RECOVERY_TRACE: &str = include_str!("../../../../proofs/quint/store/recovery.itf.json");

/// The numbers of the list the Lean file defines as `name` (`#[..]` or `[..]`).
pub(super) fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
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
    assert_eq!(vector.len() % 12, 0);
    for row in vector.chunks(12) {
        let envelope = StorageBudgetEnvelope::new(row[0], row[1], row[2], row[3])
            .expect("rows use valid envelopes");
        let usage = StorageUsage {
            resident: row[4],
            decoded: row[5],
            pinned: row[6],
            dirty: row[7],
            wal_tail: row[8],
        };
        let request = match row[9] {
            0 => StorageRequest::Resident(row[10]),
            1 => StorageRequest::Pin(row[10]),
            2 => StorageRequest::Dirty(row[10]),
            3 => StorageRequest::WalTail(row[10]),
            _ => StorageRequest::Decoded(row[10]),
        };
        assert_eq!(
            envelope.admits(&usage, request),
            row[11] == 1,
            "row {row:?}"
        );
    }
}

#[test]
fn shard_geometry_matches_the_lean_vector() {
    let rows = lean_vector(BUDGET, "shardVector");
    for row in rows.chunks(2) {
        let envelope = StorageBudgetEnvelope::new(row[0], 0, 0, 0).unwrap();
        let pool = worth_store::SharedCachePool::new(envelope);
        assert_eq!(pool.shard_count() as u64, row[1]);
        assert_eq!(envelope.shard_bytes(), row[0] / row[1]);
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
    cut: u64,
    covered: u64,
    synced: u64,
    readable: u64,
    refused: bool,
}

const WAL: &str = "wal/0000000000000001.wal";
const AFTER_CHECKPOINT: &str = "wal/0000000000000002.wal";

pub(crate) fn published_covered(disk: &RamDisk, manifest: &[u8]) -> u64 {
    let mut covered = u64::from_le_bytes(manifest[36..44].try_into().unwrap());
    let home = &manifest[8..24];
    let epoch = u32::from_le_bytes(manifest[24..28].try_into().unwrap());
    if let Some(tail) = disk.contents("durable_tail") {
        let mut best_seq = 0_u64;
        for slot in tail.as_chunks::<64>().0.iter().take(2) {
            if &slot[0..8] != b"WRSTAIL1" || &slot[8..24] != home {
                continue;
            }
            let slot_epoch = u32::from_le_bytes(slot[24..28].try_into().unwrap());
            let crc = u32::from_le_bytes(slot[60..64].try_into().unwrap());
            if slot_epoch == epoch && crc == crc32c(&slot[0..60]) {
                let seq = u64::from_le_bytes(slot[32..40].try_into().unwrap());
                let floor = u64::from_le_bytes(slot[40..48].try_into().unwrap());
                if seq >= best_seq {
                    best_seq = seq;
                    covered = covered.max(floor);
                }
            }
        }
    }
    covered
}

// This trace writes only strict or memory records of six bytes. Until
// injected damage, every frame on media was fully synced. Measure the
// valid prefix independently from the fixed layout and frame CRCs.
fn observed(disk: &RamDisk, op: &'static str, lsn: u64, receipts: u64, refused: bool) -> Observed {
    let manifest = disk.contents("manifest").unwrap();
    let wal = disk.contents(WAL).unwrap();
    let mut records = wal[40..].to_vec();
    if let Some(active) = disk.contents(AFTER_CHECKPOINT) {
        records.extend_from_slice(&active[40..]);
    }
    let (frames, remainder) = records.as_chunks::<30>();
    assert!(remainder.is_empty());
    let synced = frames.len() as u64;
    let readable = frames
        .iter()
        .take_while(|frame| frame[4..8] == crc32c(&frame[8..]).to_le_bytes())
        .count() as u64;
    Observed {
        op,
        lsn,
        receipts,
        refused,
        synced,
        readable,
        epoch: u64::from(u32::from_le_bytes(manifest[24..28].try_into().unwrap())),
        cut: u64::from_le_bytes(manifest[28..36].try_into().unwrap()),
        covered: published_covered(disk, &manifest),
    }
}

/// Keep a sealed segment behind a trailing cut. Damage the promoted
/// record inside the *active* segment with a valid strict frame after it.
fn observe_damage(disk: &RamDisk, store: Store, mut receipts: u64, seen: &mut Vec<Observed>) {
    store.checkpoint(&[], Lsn::ZERO).unwrap();
    seen.push(observed(
        disk,
        "checkpoint",
        store.last_lsn().get(),
        receipts,
        false,
    ));
    let Commit::Pending(pending) = store.commit(b"record", Durability::MemoryOnly, ()).unwrap()
    else {
        panic!()
    };
    let proof = store.make_durable(pending).unwrap();
    receipts += 1;
    seen.push(observed(
        disk,
        "upgrade",
        proof.lsn().get(),
        receipts,
        false,
    ));
    let last = store
        .commit(b"record", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    receipts += 1;
    let lsn = last.lsn().get();
    seen.push(observed(disk, "strict", lsn, receipts, false));
    drop(store);
    let wal = disk.contents(AFTER_CHECKPOINT).unwrap();
    let at = wal.len() - 31;
    assert!(disk.corrupt(AFTER_CHECKPOINT, at, &[wal[at] ^ 1]));
    let result = Store::open(RamMedia::new(disk), config(1));
    let refused = matches!(result, Err(Error::Corrupt { .. }));
    seen.push(observed(disk, "damage", lsn, receipts, refused));
}

/// Runs `ops` (0: `MemoryOnly`, 1: `StrictFullSync`, 2: power loss and
/// reopen, 3: trailing checkpoint and active WAL damage), after the first open.
fn observe(ops: &[u64]) -> Vec<Observed> {
    let disk = RamDisk::new();
    let (mut store, _) = open_ram(&disk, config(1));
    let mut seen = vec![observed(&disk, "open", 0, 0, false)];
    let mut receipts = 0;
    for &op in ops {
        if op == 3 {
            observe_damage(&disk, store, receipts, &mut seen);
            break;
        }
        if op == 2 {
            drop(store);
            disk.crash();
            let (reopened, recovery) = open_ram(&disk, config(1));
            let epoch = u64::from(reopened.epoch().get());
            let row = observed(
                &disk,
                "reopen",
                recovery.records().len() as u64,
                receipts,
                false,
            );
            assert_eq!(row.epoch, epoch);
            seen.push(row);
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
        let row = observed(
            &disk,
            if op == 0 { "memory" } else { "strict" },
            lsn,
            receipts,
            false,
        );
        assert_eq!(row.epoch, epoch);
        seen.push(row);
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
                "{{\"#meta\":{{\"index\":{index}}},\"op\":\"{}\",\"epoch\":{},\"lsn\":{},\"receipts\":{},\"cut\":{},\"covered\":{},\"synced\":{},\"readable\":{},\"refused\":{}}}",
                seen.op,
                number(seen.epoch),
                number(seen.lsn),
                number(seen.receipts), number(seen.cut), number(seen.covered), number(seen.synced), number(seen.readable), seen.refused
            )
        })
        .collect();
    format!(
        "{{\"#meta\":{{\"format\":\"ITF\",\"source\":\"crates/worth-store/tests/suite/formal_vectors.rs\"}},\n\"vars\":[\"op\",\"epoch\",\"lsn\",\"receipts\",\"cut\",\"covered\",\"synced\",\"readable\",\"refused\"],\n\"states\":[\n{}\n]}}\n",
        states.join(",\n")
    )
}

/// The recorded ITF trace is what the store does today, so replaying it
/// through the Quint model checks the model against the real store.
#[test]
fn the_recorded_recovery_trace_is_what_the_store_produces() {
    let mut ops = lean_vector(RECEIPT, "traceOps");
    ops.push(3); // trailing checkpoint, promotion, damage and refusal
    let produced = itf(&observe(&ops));
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        std::fs::write(
            std::path::Path::new(&dir).join("recovery.itf.json"),
            &produced,
        )
        .unwrap();
    }
    super::quint_traces::same_as_committed("recovery.itf.json", RECOVERY_TRACE, &produced);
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

mod audit;
mod cow_recovery;
