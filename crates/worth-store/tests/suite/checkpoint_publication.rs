//! The unified checkpoint: one manifest publication, then WAL retirement.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use worth_store::{
    Commit, Durability, Error, FaultEffect, FaultPlan, Lsn, Media, MediaOp, RamDisk, RamMedia,
    Store,
};

use crate::suite::recovery_oracle::{crash_config, Oracle};
use crate::{open_ram, Landing, ScriptedMedia, Seed};

fn page_indexes(disk: &RamDisk) -> Vec<String> {
    let names = RamMedia::new(disk).list("pages").unwrap();
    names
        .into_iter()
        .filter(|name| name.starts_with("index-"))
        .collect()
}

#[test]
fn a_checkpoint_preserves_receipts_published_during_page_flush() {
    let disk = RamDisk::new();
    let gate = Arc::new(Barrier::new(2));
    let flushing = gate.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::Write && name == "pages/slots.dat" && at == Landing::Before {
            flushing.wait();
            flushing.wait();
        }
        Ok(())
    });
    let (store, _) = Store::open(media, crate::config(1)).unwrap();
    let root = store.pages().write(b"root", &[]).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| store.checkpoint(&[root], Lsn::ZERO).unwrap());
        gate.wait();
        let receipt = store.commit_batch(&[b"later", b"latest"], Durability::StrictFullSync);
        gate.wait();
        assert_eq!(receipt.unwrap().durable().unwrap().lsn().get(), 2);
    });
    drop(store);
    disk.crash();
    // Losing the later frame must refuse even though the checkpoint needs none.
    RamMedia::new(&disk)
        .remove("wal/0000000000000001.wal")
        .unwrap();
    super::acknowledged_wal::refuses_unchanged(&disk);
}

/// One deterministic history: commits, a checkpoint, more commits, then a
/// second checkpoint and more commits, crashed at `step` of the second open.
/// Returns whether the crash point was reached.
fn crash_second_checkpoint_at(step: u64, effect: FaultEffect) -> bool {
    let disk = RamDisk::new();
    let mut oracle = Oracle::default();
    let mut seed = Seed::new(7);
    {
        let (store, recovery) = open_ram(&disk, crash_config());
        oracle.verify(&store, &recovery).unwrap();
        oracle.workload(&store, &mut seed, 12).unwrap();
        oracle.checkpoint(&store).unwrap();
        oracle.workload(&store, &mut seed, 12).unwrap();
    }
    let media = Arc::new(RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at_step(step, effect),
    ));
    let outcome =
        Store::open_shared(media.clone(), crash_config()).and_then(|(store, recovery)| {
            oracle.verify(&store, &recovery)?;
            oracle.workload(&store, &mut seed, 6)?;
            oracle.checkpoint(&store)?;
            oracle.workload(&store, &mut seed, 4)
        });
    let crashed = media.crashed();
    assert!(
        crashed || outcome.is_ok(),
        "only the planned crash may refuse: {outcome:?}"
    );
    drop(media);
    disk.crash();
    let (store, recovery) = open_ram(&disk, crash_config());
    oracle.verify(&store, &recovery).unwrap();
    assert!(
        page_indexes(&disk).len() <= 1,
        "unpublished page indexes were removed: {:?}",
        page_indexes(&disk)
    );
    crashed
}

#[test]
fn every_crash_point_around_a_checkpoint_recovers_the_previous_or_the_next_state() {
    for effect in [
        FaultEffect::CrashBefore,
        FaultEffect::CrashAfter,
        FaultEffect::TornWrite { keep: 11 },
    ] {
        let mut step = 1;
        while crash_second_checkpoint_at(step, effect) {
            step += 1;
        }
        assert!(
            step > 40,
            "the sweep covered the open, the workload and the checkpoint: {step}"
        );
    }
}

#[test]
fn a_checkpoint_retires_the_segments_at_or_below_its_cutoff() {
    let disk = RamDisk::new();
    let config = crash_config();
    let (store, _) = open_ram(&disk, config.clone());
    for n in 0..40_u8 {
        let _ = store
            .commit(&[n; 400], Durability::StrictFullSync, ())
            .unwrap();
    }
    let before = RamMedia::new(&disk).list("wal").unwrap().len();
    let receipt = store.checkpoint(&[], store.last_lsn()).unwrap();
    let after = RamMedia::new(&disk).list("wal").unwrap();
    assert_eq!(
        receipt.retired_segments, before,
        "every sealed segment is at or below the cutoff"
    );
    assert_eq!(
        after.len(),
        1,
        "only the fresh active segment remains: {after:?}"
    );
    assert_eq!((receipt.lsn.get(), receipt.generation), (40, 1));
    drop(store);
    let (store, recovery) = open_ram(&disk, config);
    assert!(recovery.records().is_empty());
    assert_eq!(recovery.report().checkpoint_lsn.get(), 40);
    let next = store
        .commit(b"next", Durability::StrictFullSync, ())
        .unwrap();
    assert_eq!(next.lsn().get(), 41);
}

#[test]
fn a_checkpoint_through_a_middle_lsn_keeps_the_records_after_it() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, crash_config());
    for n in 0..30_u8 {
        let _ = store
            .commit(&[n; 300], Durability::CheckpointSync, ())
            .unwrap();
    }
    let receipt = store.checkpoint(&[], Lsn::new(12)).unwrap();
    assert!(receipt.retired_segments >= 1);
    drop(store);
    disk.crash();
    let (_, recovery) = open_ram(&disk, crash_config());
    let lsns: Vec<u64> = recovery
        .records()
        .iter()
        .map(|record| record.lsn().get())
        .collect();
    assert_eq!(
        lsns,
        (13..=30).collect::<Vec<_>>(),
        "the checkpoint sealed every record, kept those after 12"
    );
}

#[test]
fn checkpoints_neither_run_ahead_of_the_log_nor_go_back() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, crash_config());
    for _ in 0..3 {
        let _ = store.commit(b"r", Durability::MemoryOnly, ()).unwrap();
    }
    assert!(matches!(
        store.checkpoint(&[], Lsn::new(4)),
        Err(Error::CheckpointAhead {
            through: 4,
            last: 3
        })
    ));
    store.checkpoint(&[], Lsn::new(2)).unwrap();
    let behind = store.checkpoint(&[], Lsn::new(1));
    assert!(matches!(
        behind,
        Err(Error::CheckpointBehind {
            through: 1,
            checkpointed: 2
        })
    ));
}

/// A checkpoint whose manifest write fails publishes nothing and fuses the
/// store: it refuses until a reopen, which finds the previous roots and
/// every page they reach.
#[test]
fn a_checkpoint_whose_manifest_write_fails_keeps_the_published_roots() {
    let disk = RamDisk::new();
    let refuse = Arc::new(AtomicBool::new(false));
    let armed = refuse.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |_, name, landing| {
        if name == "manifest" && landing == Landing::Before && armed.load(Ordering::SeqCst) {
            return Err(Error::Crashed);
        }
        Ok(())
    });
    let (store, _) = Store::open(media, crash_config()).unwrap();
    let pages = store.pages();
    let child = pages.write(&[7; 900], &[]).unwrap();
    let root = pages.write(b"root", &[child]).unwrap();
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    let dirty = pages.write(&[8; 300], &[]).unwrap();

    let elsewhere = pages.write(b"elsewhere", &[dirty]).unwrap();
    refuse.store(true, Ordering::SeqCst);
    assert!(store.checkpoint(&[elsewhere], store.last_lsn()).is_err());
    refuse.store(false, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&[elsewhere], store.last_lsn()),
        Err(Error::Crashed)
    ));
    drop(store);

    let (store, recovery) = Store::open(RamMedia::new(&disk), crash_config()).unwrap();
    assert_eq!(recovery.roots(), [root]);
    assert_eq!(&*store.pages().read(child).unwrap(), &[7; 900]);
    assert_eq!(&*store.pages().read(root).unwrap(), b"root");
}

/// Commits that only write, landing while checkpoints seal the log, are
/// synced before their segment stops being the one strict commits sync:
/// once a strict commit settles them, every one survives a crash.
#[test]
fn commits_landing_while_a_checkpoint_seals_the_log_are_synced_before_the_roll() {
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_sync_delay(Duration::from_millis(1));
    let (store, _) = Store::open(media, crash_config()).unwrap();
    let store = Arc::new(store);
    let cutoff = store
        .commit(b"cutoff", Durability::StrictFullSync, ())
        .unwrap()
        .lsn();
    let stop = Arc::new(AtomicBool::new(false));
    let committers: Vec<_> = (0..4_u8)
        .map(|thread| {
            let (store, stop) = (store.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut pending = Vec::new();
                while !stop.load(Ordering::SeqCst) {
                    match store
                        .commit(&[thread; 32], Durability::CheckpointSync, ())
                        .unwrap()
                    {
                        Commit::Pending(open) => pending.push(open),
                        Commit::Durable(_) => {}
                    }
                }
                pending
            })
        })
        .collect();
    for _ in 0..30 {
        store.checkpoint(&[], cutoff).unwrap();
    }
    stop.store(true, Ordering::SeqCst);
    let pending: Vec<_> = committers
        .into_iter()
        .flat_map(|committer| committer.join().unwrap())
        .collect();
    let _ = store
        .commit(b"strict", Durability::StrictFullSync, ())
        .unwrap();
    for open in pending {
        store.make_durable(open).unwrap();
    }
    let last = store.last_lsn().get();
    drop(store);
    disk.crash();
    let (_, recovery) = open_ram(&disk, crash_config());
    let lsns: Vec<u64> = recovery
        .records()
        .iter()
        .map(|record| record.lsn().get())
        .collect();
    assert_eq!(lsns, (2..=last).collect::<Vec<_>>());
}

/// Removals that fail after the manifest is published (old segments, the
/// previous page index) are finished by the next open.
#[test]
fn removals_that_fail_after_a_published_checkpoint_are_finished_on_reopen() {
    let disk = RamDisk::new();
    let failing = Arc::new(AtomicBool::new(false));
    let armed = failing.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, landing| {
        if op == MediaOp::Remove
            && landing == Landing::Before
            && (name.starts_with("wal/") || name.starts_with("pages/index-"))
            && armed.load(Ordering::SeqCst)
        {
            return Err(Error::Crashed);
        }
        Ok(())
    });
    let (store, _) = Store::open(media, crash_config()).unwrap();
    let first = store.pages().write(b"first root", &[]).unwrap();
    store.checkpoint(&[first], store.last_lsn()).unwrap();
    for n in 0..20_u8 {
        let _ = store
            .commit(&[n; 400], Durability::StrictFullSync, ())
            .unwrap();
    }
    let second = store.pages().write(b"second root", &[]).unwrap();
    failing.store(true, Ordering::SeqCst);
    let unfinished = store.checkpoint(&[second], store.last_lsn());
    assert!(unfinished.is_err(), "{unfinished:?}");
    assert_eq!(page_indexes(&disk).len(), 2, "the old index stayed");
    assert!(RamMedia::new(&disk).list("wal").unwrap().len() > 1);
    drop(store);

    let (store, recovery) = open_ram(&disk, crash_config());
    assert_eq!(recovery.roots(), [second]);
    assert_eq!(recovery.report().checkpoint_lsn.get(), 20);
    assert_eq!(page_indexes(&disk).len(), 1, "{:?}", page_indexes(&disk));
    let segments = RamMedia::new(&disk).list("wal").unwrap();
    assert_eq!(
        segments.len(),
        1,
        "only the open segment stays: {segments:?}"
    );
    assert_eq!(&*store.pages().read(second).unwrap(), b"second root");
}
