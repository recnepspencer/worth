//! Records past one WAL frame, as the sealed-receipt model's
//! `chunkedTraceVector` states them: a strict chunked commit takes one stamp,
//! and a chunked commit cut by a process exit is never recovered.

use worth_store::{Media, MediaOp};

use super::*;
use crate::suite::chunked_wal::{is_wal, payload, MIB};
use crate::ScriptedMedia;

/// The model's `chunkCount`: a 17 MiB record is five chunk frames.
const RECORD: usize = 17 * MIB;

/// Every byte in the WAL directory, segment by segment.
fn wal_bytes(disk: &RamDisk) -> Vec<(String, usize)> {
    let mut names = RamMedia::new(disk).list("wal").unwrap();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let len = disk.contents(&format!("wal/{name}")).unwrap().len();
            (name, len)
        })
        .collect()
}

/// A WAL segment's header ahead of its first frame.
const SEGMENT_HEADER: usize = 40;
/// A frame header: payload length, CRC32C, LSN, epoch, kind, reserved.
const FRAME_HEADER: usize = 24;

/// The whole frames on disk, walked as the recovery scan steps them: each
/// frame ends its header and declared payload past its start. Every segment
/// must end exactly at a frame end, so no torn frame is left behind.
fn wal_frames(disk: &RamDisk) -> u64 {
    let mut frames = 0;
    for (name, len) in wal_bytes(disk) {
        let bytes = disk.contents(&format!("wal/{name}")).unwrap();
        let mut at = SEGMENT_HEADER;
        while at < len {
            let declared = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            at += FRAME_HEADER + usize::try_from(declared).unwrap();
            frames += 1;
        }
        assert_eq!(at, len, "{name} ends at a frame end");
    }
    frames
}

/// One public operation and what it returned: a commit's `(epoch, lsn)` or a
/// reopen's `(epoch, recovered records)`, with the durable receipts so far.
pub(in crate::suite) struct Step {
    pub(in crate::suite) op: &'static str,
    pub(in crate::suite) epoch: u64,
    pub(in crate::suite) lsn: u64,
    pub(in crate::suite) receipts: u64,
    /// Whole frames on disk after a durable commit or a recovery; `0` after
    /// a `MemoryOnly` commit, whose frame may not have landed yet.
    pub(in crate::suite) frames: u64,
}

/// The model op names, by Lean op code.
const OPS: [&str; 5] = ["memory", "strict", "reopen", "chunked", "torn"];

/// Runs the model's ops (0: `MemoryOnly`, 1: `StrictFullSync`, 2: power loss
/// and reopen, 3: strict chunked commit, 4: power loss, a chunked commit cut
/// by a process exit inside its chunk sequence, and reopen).
pub(in crate::suite) fn replay(ops: &[u64]) -> Vec<Step> {
    let disk = RamDisk::new();
    let (mut store, _) = open_ram(&disk, config(1));
    let mut produced = Vec::new();
    let mut receipts = 0;
    for (index, &op) in ops.iter().enumerate() {
        let seed = u8::try_from(index).unwrap();
        let name = OPS[usize::try_from(op).unwrap()];
        match op {
            0 | 1 | 3 => {
                let commit = if op == 3 {
                    store.commit_owned(payload(RECORD, seed), Durability::StrictFullSync, ())
                } else if op == 1 {
                    store.commit(b"record", Durability::StrictFullSync, ())
                } else {
                    store.commit(b"record", Durability::MemoryOnly, ())
                }
                .unwrap();
                let (epoch, lsn) = (u64::from(commit.stamp().epoch().get()), commit.lsn().get());
                assert_eq!(commit.durable().is_some(), op != 0);
                receipts += u64::from(op != 0);
                produced.push(Step {
                    op: name,
                    epoch,
                    lsn,
                    receipts,
                    frames: if op == 0 { 0 } else { wal_frames(&disk) },
                });
            }
            _ => {
                drop(store);
                disk.crash();
                if op == 4 {
                    // The third WAL append is always inside the sequence:
                    // Begin and a Cont land, or a fresh segment's header
                    // and Begin do.
                    let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
                        MediaOp::Append,
                        is_wal,
                        3,
                        None,
                    );
                    let (cut, _) = Store::open(media, config(1)).unwrap();
                    let wide = payload(RECORD, seed);
                    let before = wal_bytes(&disk);
                    assert!(cut
                        .commit_owned(wide, Durability::StrictFullSync, ())
                        .is_err());
                    drop(cut);
                    let landed = wal_bytes(&disk);
                    assert_ne!(landed, before, "chunk frames land before the exit");
                    let (reopened, recovery) = open_ram(&disk, config(1));
                    // Every earlier segment keeps its length; a segment the
                    // record rolled into keeps only its header.
                    for (name, len) in wal_bytes(&disk) {
                        let prior = before.iter().find(|(n, _)| *n == name).map_or(40, |p| p.1);
                        assert_eq!(len, prior, "recovery cuts the whole sequence in {name}");
                    }
                    produced.push(Step {
                        op: name,
                        epoch: u64::from(reopened.epoch().get()),
                        lsn: recovery.records().len() as u64,
                        receipts,
                        frames: wal_frames(&disk),
                    });
                    store = reopened;
                    continue;
                }
                let (reopened, recovery) = open_ram(&disk, config(1));
                produced.push(Step {
                    op: name,
                    epoch: u64::from(reopened.epoch().get()),
                    lsn: recovery.records().len() as u64,
                    receipts,
                    frames: wal_frames(&disk),
                });
                store = reopened;
            }
        }
    }
    produced
}

#[test]
fn chunked_commits_and_cut_sequences_match_the_sealed_receipt_trace() {
    let ops = lean_vector(RECEIPT, "chunkedTraceOps");
    assert!(ops.contains(&3) && ops.contains(&4));
    let produced: Vec<u64> = replay(&ops)
        .iter()
        .flat_map(|step| [step.epoch, step.lsn])
        .collect();
    assert_eq!(produced, lean_vector(RECEIPT, "chunkedTraceVector"));
}
