//! The RamDisk power-loss model and its crash points.

use worth_store::{
    AchievedDurability, Error, FaultEffect, FaultPlan, Media, MediaOp, RamDisk, RamMedia, Store,
    SyncStrength,
};

use crate::{config, ScriptedMedia};

#[test]
fn unsynced_bytes_vanish_on_power_loss_and_synced_bytes_survive() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    media.append("d/file", b"kept").unwrap();
    media.sync("d/file", SyncStrength::Full).unwrap();
    media.sync_namespace("d").unwrap();
    media.append("d/file", b"-lost").unwrap();
    assert_eq!(disk.contents("d/file").unwrap(), b"kept-lost");
    disk.crash();
    assert_eq!(disk.contents("d/file").unwrap(), b"kept");
    assert_eq!(disk.crashes(), 1);
}

#[test]
fn a_new_name_needs_its_directory_synced_to_survive_power_loss() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    for name in ["d/unpublished", "e/published"] {
        media.append(name, b"bytes").unwrap();
        media.sync(name, SyncStrength::Full).unwrap();
    }
    media.sync_namespace("e").unwrap();
    disk.crash();
    assert_eq!(disk.contents("d/unpublished"), None);
    assert_eq!(disk.contents("e/published").unwrap(), b"bytes");
}

#[test]
fn recovery_preserves_a_visible_segment_name_across_subsequent_power_loss() {
    let disk = RamDisk::new();
    let interrupted = || {
        ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
            MediaOp::SyncNamespace,
            |dir| dir == "wal",
            1,
            None,
        )
    };
    // Process exit after syncing the header leaves the new name visible.
    assert!(matches!(
        Store::open(interrupted(), config(1)),
        Err(Error::Crashed)
    ));
    assert!(disk.contents("wal/0000000000000001.wal").is_some());
    let before = disk.contents("manifest").unwrap();
    // The same interruption during recovery must precede epoch reservation.
    assert!(matches!(
        Store::open(interrupted(), config(1)),
        Err(Error::Crashed)
    ));
    assert_eq!(disk.contents("manifest").unwrap(), before);
    let (store, _) = Store::open(RamMedia::new(&disk), config(1)).unwrap();
    let proof = store
        .commit(b"saved", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    disk.crash();
    let (_, recovery) = Store::open(RamMedia::new(&disk), config(1)).unwrap();
    assert_eq!(recovery.records()[0].stamp(), proof.stamp());
    assert_eq!(recovery.records()[0].payload(), b"saved");
}

#[test]
fn atomic_replace_crashes_leave_the_old_or_the_new_bytes_never_a_mix() {
    for (effect, expected) in [
        (FaultEffect::CrashBefore, b"old!".as_slice()),
        (FaultEffect::CrashAfter, b"new"),
    ] {
        let disk = RamDisk::new();
        RamMedia::new(&disk)
            .atomic_replace("manifest", b"old!")
            .unwrap();
        let media = RamMedia::with_faults(
            &disk,
            FaultPlan::crash_at(MediaOp::AtomicReplace, 1, effect),
        );
        assert!(matches!(
            media.atomic_replace("manifest", b"new"),
            Err(Error::Crashed)
        ));
        assert_eq!(disk.contents("manifest").unwrap(), expected);
    }
}

#[test]
fn a_torn_append_lands_only_its_prefix() {
    let disk = RamDisk::new();
    let setup = RamMedia::new(&disk);
    setup.append("log", b"head").unwrap();
    setup.sync("log", SyncStrength::Full).unwrap();
    setup.sync_namespace("").unwrap();
    drop(setup);
    let media = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::Append, 1, FaultEffect::TornWrite { keep: 3 }),
    );
    assert!(matches!(media.append("log", b"tail"), Err(Error::Crashed)));
    assert_eq!(disk.contents("log").unwrap(), b"headtai");
    assert!(media.crashed());
    assert!(
        matches!(media.read_range("log", 0, 4), Err(Error::Crashed)),
        "a crashed handle refuses everything"
    );
}

#[test]
fn crash_before_a_sync_loses_the_unsynced_append() {
    let disk = RamDisk::new();
    let media = RamMedia::with_faults(
        &disk,
        FaultPlan::crash_at(MediaOp::Sync, 1, FaultEffect::CrashBefore),
    );
    media.append("log", b"pending").unwrap();
    assert!(matches!(
        media.sync("log", SyncStrength::Full),
        Err(Error::Crashed)
    ));
    assert_eq!(disk.contents("log"), None);
}

#[test]
fn only_one_writer_holds_the_media_lock_at_a_time() {
    let disk = RamDisk::new();
    let (first, second) = (RamMedia::new(&disk), RamMedia::new(&disk));
    let lease = first.lock().unwrap();
    assert!(matches!(first.lock(), Err(Error::WriterLocked)));
    assert!(matches!(second.lock(), Err(Error::WriterLocked)));
    drop(lease);
    drop(first);
    let _lease = second.lock().unwrap();
    drop(second);
    let (store, _) = Store::open(RamMedia::new(&disk), config(1)).unwrap();
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(1)),
        Err(Error::WriterLocked)
    ));
    drop(store);
}

#[test]
fn names_that_escape_or_are_malformed_are_refused() {
    let media = RamMedia::new(&RamDisk::new());
    for name in ["", "/abs", "../up", "a/../b", "a//b", "a/./b", "trailing/"] {
        assert!(
            matches!(media.append(name, b"x"), Err(Error::InvalidName { .. })),
            "{name:?}"
        );
    }
}

#[test]
fn bit_rot_is_durable_and_reaches_readers() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    media.atomic_replace("blob", b"abcdef").unwrap();
    assert!(disk.corrupt("blob", 2, b"Z"));
    disk.crash();
    let reopened = RamMedia::new(&disk);
    assert_eq!(reopened.read_range("blob", 0, 6).unwrap(), b"abZdef");
    assert!(
        !disk.corrupt("blob", 6, b"!"),
        "corruption past the end is refused"
    );
}

#[test]
fn a_power_loss_ends_every_handle_opened_before_it() {
    let disk = RamDisk::new();
    let before = RamMedia::new(&disk);
    before.append("f", b"kept").unwrap();
    before.sync("f", SyncStrength::Full).unwrap();
    before.sync_namespace("").unwrap();
    disk.crash();
    assert!(matches!(before.append("f", b"late"), Err(Error::Crashed)));
    assert!(matches!(before.read_range("f", 0, 4), Err(Error::Crashed)));
    let after = RamMedia::new(&disk);
    assert_eq!(after.read_range("f", 0, 4).unwrap(), b"kept");
    assert_eq!(
        disk.contents("f").unwrap(),
        b"kept",
        "the dead handle wrote nothing"
    );
}

#[test]
fn counters_observe_each_operation_kind() {
    let media = RamMedia::new(&RamDisk::new());
    let observer = media.observer();
    media.append("f", b"12345").unwrap();
    media.write_at("f", 1, b"x").unwrap();
    assert_eq!(
        media.sync("f", SyncStrength::Barrier).unwrap(),
        AchievedDurability::PowerLoss
    );
    media.sync("f", SyncStrength::Full).unwrap();
    media.sync_namespace("").unwrap();
    media.read_range("f", 0, 5).unwrap();
    media.atomic_replace("g", b"1").unwrap();
    media.truncate("f", 2).unwrap();
    media.remove("g").unwrap();
    let seen = observer.snapshot();
    assert_eq!(
        (seen.writes, seen.write_bytes, seen.reads, seen.read_bytes),
        (2, 7, 1, 5),
        "replaced bytes count as written"
    );
    assert_eq!(
        (seen.barrier_syncs, seen.full_syncs, seen.namespace_syncs),
        (1, 1, 1)
    );
    assert_eq!(
        (seen.atomic_replaces, seen.truncations, seen.removals),
        (1, 1, 1)
    );
}
