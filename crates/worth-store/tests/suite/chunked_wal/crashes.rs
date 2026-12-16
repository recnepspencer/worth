//! A chunked record is all or nothing across process exits and power loss
//! at any byte of any chunk, including a second crash during repair.

use worth_store::{Durability, FaultEffect, FaultPlan, MediaOp, RamDisk, RamMedia, Store};

use super::{is_wal, landed_unsynced, payload, seeded, MIB, SLICE, WAL};
use crate::{config, open_ram, ScriptedMedia};

/// Wire bytes of each chunk of a 17 MiB record: `Begin`, three `Cont`, `End`.
const CHUNKS: [usize; 5] = [
    24 + 16 + SLICE,
    24 + 4 + SLICE,
    24 + 4 + SLICE,
    24 + 4 + SLICE,
    24 + 36 + MIB,
];
const SEED_END: usize = 40 + 24 + 4;

/// The process exits at the `nth` chunk append, landing `torn` bytes of it.
fn exit_at_chunk(disk: &RamDisk, nth: u64, torn: Option<usize>) {
    let media = ScriptedMedia::new(RamMedia::new(disk)).stopping_at_named(
        MediaOp::Append,
        is_wal,
        nth,
        torn,
    );
    let (store, _) = Store::open(media, config(1)).unwrap();
    assert!(store
        .commit_owned(payload(17 * MIB, 9), Durability::StrictFullSync, ())
        .is_err());
}

fn assert_only_the_seed(disk: &RamDisk, truncated: usize) {
    let (store, recovery) = open_ram(disk, config(1));
    let payloads: Vec<&[u8]> = recovery.records().iter().map(|r| r.payload()).collect();
    assert_eq!(payloads, [b"seed".as_slice()]);
    assert_eq!(recovery.report().truncated_bytes, truncated as u64);
    assert_eq!(disk.contents(WAL).unwrap().len(), SEED_END);
    let next = store
        .commit(b"next", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(next.lsn().get(), 2);
}

/// Every complete chunk before the exit, and any prefix of the chunk being
/// written, stays visible to recovery, which cuts all of it.
#[test]
fn a_process_exit_at_any_chunk_append_recovers_exactly_the_prior_records() {
    for nth in 1..=5_u64 {
        for torn in [None, Some(7), Some(24 + 40 + 1000)] {
            let disk = seeded();
            exit_at_chunk(&disk, nth, torn);
            let landed: usize = CHUNKS[..nth as usize - 1].iter().sum::<usize>()
                + torn.unwrap_or(0).min(CHUNKS[nth as usize - 1]);
            assert_eq!(disk.contents(WAL).unwrap().len(), SEED_END + landed);
            assert_only_the_seed(&disk, landed);
        }
    }
}

/// All chunks landed but the sync never ran: the record is a whole,
/// unacknowledged tail, and recovery keeps it intact.
#[test]
fn an_unsynced_but_complete_chunked_tail_is_recovered_whole() {
    let record = payload(17 * MIB, 9);
    let disk = landed_unsynced(&record);
    let (_, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.records().len(), 2);
    assert_eq!(recovery.records()[1].payload(), record.as_slice());
    assert_eq!(recovery.report().truncated_bytes, 0);
}

/// A repair interrupted at any step (process exit or power loss) leaves a
/// log the next open repairs the same way.
#[test]
fn a_second_crash_during_repair_of_a_torn_chunk_converges() {
    let torn = CHUNKS[0] + CHUNKS[1] + 1000;
    let mut interrupted = 0;
    // An open that completes within `step` operations completes at any
    // later step too: stop there.
    'steps: for step in 1.. {
        for power_loss in [false, true] {
            let disk = seeded();
            exit_at_chunk(&disk, 3, Some(1000));
            let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at(step, None);
            if Store::open(media, config(1)).is_ok() {
                break 'steps;
            }
            interrupted += 1;
            if power_loss {
                disk.crash();
            }
            let len = disk.contents(WAL).unwrap().len();
            assert!(len == SEED_END || len == SEED_END + torn, "{step}");
            assert_only_the_seed(&disk, len - SEED_END);
        }
    }
    assert!(interrupted >= 4, "only {interrupted} interrupted opens");
}

/// Power loss mid-record: chunks still in the page cache vanish, and only a
/// torn chunk that reached the platter is left to cut. Earlier records,
/// chunked or not, survive under any later admission ceiling.
#[test]
fn power_loss_inside_a_chunked_record_keeps_every_earlier_record() {
    let wide = payload(32 * MIB, 5);
    for (nth, effect) in [
        (1, FaultEffect::TornWrite { keep: 4096 }),
        (3, FaultEffect::TornWrite { keep: 4096 }),
        (3, FaultEffect::CrashAfter),
        (8, FaultEffect::CrashBefore),
    ] {
        let disk = seeded();
        // Both records share the first segment, so a torn chunk is its tail.
        let cfg = config(1)
            .with_max_commit_bytes(64 << 20)
            .with_segment_bytes(256 << 20);
        let (store, _) = Store::open(RamMedia::new(&disk), cfg.clone()).unwrap();
        let _ = store
            .commit_owned(wide.clone(), Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        drop(store);
        let plan = FaultPlan::crash_at(MediaOp::Append, nth, effect);
        let (faulting, _) = Store::open(RamMedia::with_faults(&disk, plan), cfg).unwrap();
        assert!(matches!(
            faulting.commit_owned(wide.clone(), Durability::StrictFullSync, ()),
            Err(worth_store::Error::Crashed)
        ));
        drop(faulting);
        disk.crash();
        let lower = config(1)
            .with_max_commit_bytes(16 << 20)
            .with_segment_bytes(256 << 20);
        let (_, recovery) = Store::open(RamMedia::new(&disk), lower).unwrap();
        assert_eq!(recovery.records().len(), 2, "{nth} {effect:?}");
        assert_eq!(recovery.records()[1].payload(), wide.as_slice());
        let torn = matches!(effect, FaultEffect::TornWrite { .. });
        assert_eq!(
            recovery.report().truncated_bytes > 0,
            torn,
            "{nth} {effect:?}"
        );
    }
}
