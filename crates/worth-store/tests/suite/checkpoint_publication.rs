//! The unified checkpoint: one manifest publication, then WAL retirement.

use std::sync::Arc;

use worth_store::{
    Durability, Error, FaultEffect, FaultPlan, Lsn, Media, RamDisk, RamMedia, Store,
};

use crate::suite::recovery_oracle::{crash_config, Oracle};
use crate::{open_ram, Seed};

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
