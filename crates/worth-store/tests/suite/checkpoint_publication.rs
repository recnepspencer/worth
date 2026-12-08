//! The unified checkpoint: one manifest publication, then WAL retirement.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_store::{
    Durability, Error, FaultEffect, FaultPlan, Lsn, Media, RamDisk, RamMedia, Store,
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

/// A checkpoint whose manifest is not published retires nothing: the pages
/// only the previous roots reach stay readable, linkable and pinnable, and
/// a later checkpoint of those roots succeeds.
#[test]
fn a_checkpoint_whose_manifest_write_fails_keeps_every_live_page() {
    let disk = RamDisk::new();
    let refuse = Arc::new(AtomicBool::new(false));
    let armed = refuse.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_replace_hook(move |name, landing| {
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

    let elsewhere = pages.write(b"elsewhere", &[]).unwrap();
    refuse.store(true, Ordering::SeqCst);
    assert!(store.checkpoint(&[elsewhere], store.last_lsn()).is_err());
    refuse.store(false, Ordering::SeqCst);

    assert_eq!(&*pages.read(child).unwrap(), &[7; 900]);
    assert_eq!(&*pages.read(dirty).unwrap(), &[8; 300]);
    let pin = pages.pin_root(root).unwrap();
    let linked = pages
        .write(b"links the old child", &[child, dirty])
        .unwrap();
    let receipt = store.checkpoint(&[root, linked], store.last_lsn()).unwrap();
    assert_eq!(
        receipt.retired_pages, 1,
        "only the unpublished root is retired"
    );
    drop((pin, store));

    let (store, recovery) = Store::open(RamMedia::new(&disk), crash_config()).unwrap();
    assert_eq!(recovery.roots(), [root, linked]);
    assert_eq!(&*store.pages().read(child).unwrap(), &[7; 900]);
    assert_eq!(&*store.pages().read(dirty).unwrap(), &[8; 300]);
}
