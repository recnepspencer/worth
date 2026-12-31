//! Seeded crash testing: crashes mid-WAL, mid-checkpoint and mid-recovery.
//!
//! Each seed runs three rounds against one medium. A round opens the store
//! (recovery is checked against the oracle), runs a seeded workload of
//! commits at every tier, `make_durable` calls and checkpoints, and is cut
//! short by a crash at a seeded media operation. Some rounds crash during
//! the open itself, including right between the recovery epoch reservation
//! and the tail truncation, so most seeds crash twice or three times before
//! the final clean open is checked.

use worth_store::{
    Error, FaultEffect, FaultPlan, FsMedia, MediaOp, RamDisk, RamMedia, Recovery, Store,
};

use crate::suite::recovery_oracle::{crash_config, Oracle};
use crate::{open_ram, scratch_dir, Landing, ScriptedMedia, Seed};

/// Terminate without destructors on both sides of the manifest rename.
/// The old checkpoint needs WAL replay, the new one must not replay it.
#[test]
fn process_exit_at_manifest_publication_keeps_the_checkpoint_and_wal_consistent() {
    const CHILD: &str = "WORTH_CHECKPOINT_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let armed = Arc::new(AtomicBool::new(false));
        let publishing = armed.clone();
        let point = std::env::var("WORTH_PUBLICATION").unwrap();
        let media = ScriptedMedia::new(FsMedia::open(&dir).unwrap()).with_payload_hook(Box::new(
            move |op, name, at, bytes| {
                if publishing.load(Ordering::Acquire)
                    && op == MediaOp::AtomicReplace
                    && name == "manifest"
                {
                    match (point.as_str(), at) {
                        ("before", Landing::Before) | ("after", Landing::After) => {
                            std::process::exit(43);
                        }
                        ("renamed", Landing::Before) => {
                            exit_after_rename(std::path::Path::new(&dir), bytes);
                        }
                        _ => {}
                    }
                }
                Ok(())
            },
        ));
        let (store, _) = Store::open(media, crash_config()).unwrap();
        for value in [1, 2] {
            let _ = store
                .commit(&[value], worth_store::Durability::StrictFullSync, ())
                .unwrap();
            let root = store.pages().write(&[value], &[]).unwrap();
            armed.store(value == 2, Ordering::Release);
            store.checkpoint(&[root], store.last_lsn()).unwrap();
        }
        panic!("did not interrupt publication");
    }

    for (point, checkpoint) in [("before", 1_u8), ("renamed", 2), ("after", 2)] {
        let dir = scratch_dir(&format!("checkpoint-{point}"));
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "suite::crash_recovery::process_exit_at_manifest_publication_keeps_the_checkpoint_and_wal_consistent"])
            .env(CHILD, &dir)
            .env("WORTH_PUBLICATION", point)
            .status().unwrap();
        assert_eq!(status.code(), Some(43));
        let (store, recovery) = Store::open(FsMedia::open(&dir).unwrap(), crash_config()).unwrap();
        assert_eq!(
            recovery.report().checkpoint_lsn.get(),
            u64::from(checkpoint)
        );
        assert_eq!(
            &*store.pages().read(recovery.roots()[0]).unwrap(),
            &[checkpoint]
        );
        assert_eq!(store.last_lsn().get(), 2);
        if checkpoint == 1 {
            assert_eq!(recovery.records().len(), 1);
            assert_eq!(recovery.records()[0].payload(), &[2]);
        } else {
            assert!(recovery.records().is_empty());
        }
    }
}

/// Inject a crash inside the Media operation. Publish the actual checkpoint
/// bytes with a file sync and a same-directory rename, stopping short of
/// syncing the directory. This exercises recovery, not physical power loss.
pub(super) fn exit_after_rename(dir: &std::path::Path, bytes: &[u8]) -> ! {
    use std::io::Write;

    let staged = dir.join("manifest.crash.tmp");
    let mut file = std::fs::File::create_new(&staged).unwrap();
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
    drop(file);
    std::fs::rename(staged, dir.join("manifest")).unwrap();
    std::process::exit(43);
}

const SEEDS: u64 = 256;
const ROUNDS: usize = 3;

fn effect(seed: &mut Seed) -> FaultEffect {
    match seed.below(3) {
        0 => FaultEffect::CrashBefore,
        1 => FaultEffect::CrashAfter,
        _ => FaultEffect::TornWrite {
            keep: seed.below(64) as usize,
        },
    }
}

/// One seeded round on a RamDisk: the crash point falls in the open a
/// quarter of the time, otherwise anywhere in the workload.
fn ram_round(disk: &RamDisk, seed: &mut Seed, oracle: &mut Oracle) {
    let plan = match seed.below(8) {
        0 => FaultPlan::crash_at(MediaOp::Truncate, 1, FaultEffect::CrashBefore),
        1 => FaultPlan::crash_at_step(1 + seed.below(16), effect(seed)),
        _ => FaultPlan::crash_at_step(1 + seed.below(160), effect(seed)),
    };
    match Store::open(RamMedia::with_faults(disk, plan), crash_config()) {
        Ok((store, recovery)) => {
            if oracle.verify(&store, &recovery).is_ok() {
                let _ = oracle.workload(&store, seed, 40);
            }
        }
        Err(Error::Crashed) => {}
        Err(error) => panic!("recovery refused: {error}"),
    }
    disk.crash();
}

fn ram_seed(seed_value: u64) -> Oracle {
    let disk = RamDisk::new();
    let mut seed = Seed::new(seed_value);
    let mut oracle = Oracle::default();
    for _ in 0..ROUNDS {
        ram_round(&disk, &mut seed, &mut oracle);
    }
    let (store, recovery) = open_ram(&disk, crash_config());
    oracle
        .verify(&store, &recovery)
        .expect("a clean open reads its checkpoint");
    oracle
}

#[test]
fn seeded_double_crashes_on_ram_media_keep_every_durable_commit() {
    let (mut recoveries, mut durable) = (0, 0);
    for seed in 0..SEEDS {
        let oracle = ram_seed(seed);
        recoveries += oracle.recoveries;
        durable += oracle.durable_commits();
    }
    assert!(
        recoveries > SEEDS as usize * 2,
        "too few recoveries were exercised: {recoveries}"
    );
    assert!(
        durable > SEEDS as usize * 10,
        "too few durable commits were exercised: {durable}"
    );
}

fn open_interrupted(
    dir: &std::path::Path,
    stop_at: u64,
    torn: Option<usize>,
) -> Result<(Store, Recovery), Error> {
    let media = ScriptedMedia::new(FsMedia::open(dir)?).stopping_at(stop_at, torn);
    Store::open(media, crash_config())
}

fn fs_seed(seed_value: u64) -> Oracle {
    let dir = scratch_dir(&format!("crash-{seed_value}"));
    let mut seed = Seed::new(seed_value);
    let mut oracle = Oracle::default();
    for _ in 0..ROUNDS {
        let torn = (seed.below(2) == 0).then(|| seed.below(64) as usize);
        let window = if seed.below(4) == 0 { 16 } else { 80 };
        let stop_at = 1 + seed.below(window);
        match open_interrupted(&dir, stop_at, torn) {
            Ok((store, recovery)) => {
                if oracle.verify(&store, &recovery).is_ok() {
                    let _ = oracle.workload(&store, &mut seed, 8);
                }
            }
            Err(Error::Crashed) => {}
            Err(error) => panic!("recovery refused: {error}"),
        }
    }
    let (store, recovery) =
        Store::open(FsMedia::open(&dir).expect("reopens"), crash_config()).expect("recovers");
    oracle
        .verify(&store, &recovery)
        .expect("a clean open reads its checkpoint");
    drop(store);
    std::fs::remove_dir_all(&dir).expect("scratch cleanup");
    oracle
}

/// Real WAL and manifest flushes share a device. Keep each test within
/// the ordinary timeout while retaining all 256 seeds and three rounds.
fn fs_partition(part: u64) {
    const WIDTH: u64 = SEEDS / 8;
    let mut recoveries = 0;
    for seed in part * WIDTH..(part + 1) * WIDTH {
        recoveries += fs_seed(seed).recoveries;
    }
    assert!(
        recoveries > 2 * WIDTH as usize,
        "too few recoveries were exercised: {recoveries}"
    );
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_first_partition() {
    fs_partition(0);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_second_partition() {
    fs_partition(1);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_third_partition() {
    fs_partition(2);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_fourth_partition() {
    fs_partition(3);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_fifth_partition() {
    fs_partition(4);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_sixth_partition() {
    fs_partition(5);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_seventh_partition() {
    fs_partition(6);
}

#[test]
fn interrupted_fs_media_keeps_every_durable_commit_eighth_partition() {
    fs_partition(7);
}

/// A crash between the epoch reservation and the truncation leaves the torn
/// tail in place but the new epoch durable; the next open reserves another.
#[test]
fn repeated_and_mixed_recovery_crashes_preserve_receipts_and_reserve_fresh_epochs() {
    for depth in [1, 2, 4, 8, 16, 32, 64, 128] {
        for mixed in [false, true] {
            interrupt_recovery(depth, mixed);
        }
    }
}

fn interrupt_recovery(depth: u32, mixed: bool) {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, crash_config());
    let kept = store
        .commit(b"kept", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let torn = FaultPlan::crash_at(MediaOp::Append, 1, FaultEffect::TornWrite { keep: 30 });
    let (store, _) = Store::open(RamMedia::with_faults(&disk, torn), crash_config()).unwrap();
    assert!(matches!(
        store.commit(&[5; 100], worth_store::Durability::StrictFullSync, ()),
        Err(Error::Crashed)
    ));
    drop(store);
    let segment = "wal/0000000000000001.wal";
    let torn_len = disk.contents(segment).unwrap().len();

    let mut epoch = 3;
    for n in 0..depth {
        let (op, effect, reserved) = match if mixed { n % 5 } else { 4 } {
            0 => (MediaOp::Sync, FaultEffect::CrashBefore, false),
            1 => (MediaOp::Sync, FaultEffect::CrashAfter, false),
            2 => (MediaOp::AtomicReplace, FaultEffect::CrashBefore, false),
            3 => (MediaOp::AtomicReplace, FaultEffect::CrashAfter, true),
            _ => (MediaOp::Truncate, FaultEffect::CrashBefore, true),
        };
        let plan = FaultPlan::crash_at(op, 1, effect);
        let refused = Store::open(RamMedia::with_faults(&disk, plan), crash_config());
        assert!(matches!(refused, Err(Error::Crashed)), "cut {n} of {depth}");
        assert_eq!(disk.contents(segment).unwrap().len(), torn_len);
        epoch += u32::from(reserved);
    }
    assert_eq!(disk.crashes(), u64::from(depth) + 1);
    let (store, recovery) = open_ram(&disk, crash_config());
    let report = recovery.report();
    assert_eq!(report.epoch.get(), epoch);
    assert_eq!(report.truncated_bytes, 30);
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(recovery.records()[0].stamp(), kept.stamp());
    let next = store
        .commit(b"next", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!((next.stamp().epoch().get(), next.lsn().get()), (epoch, 2));
    drop(store);
    disk.crash();
    let (_, again) = open_ram(&disk, crash_config());
    assert_eq!(again.records().len(), 2);
    for (record, proof, payload) in [
        (&again.records()[0], kept, b"kept"),
        (&again.records()[1], next, b"next"),
    ] {
        assert_eq!(record.stamp(), proof.stamp());
        assert_eq!(record.payload(), payload);
    }
}

/// The same double crash on a real file system: the open interrupted just
/// before it truncates keeps the torn tail on disk, but its epoch
/// reservation is already durable, so the next open reserves a newer
/// epoch, truncates the tail and keeps the durable record.
#[test]
fn a_second_crash_before_truncation_on_fs_media_still_reserves_fresh_epochs() {
    let dir = scratch_dir("double-crash");
    let segment = dir.join("wal/0000000000000001.wal");
    let open = |media: ScriptedMedia<FsMedia>| Store::open(media, crash_config());
    let fs = || ScriptedMedia::new(FsMedia::open(&dir).unwrap());
    let (store, _) = open(fs()).unwrap();
    let kept = store
        .commit(b"kept", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let durable_len = std::fs::metadata(&segment).unwrap().len();

    let (store, _) = open(fs().stopping_at_op(MediaOp::Append, 1, Some(30))).unwrap();
    assert!(matches!(
        store.commit(&[5; 100], worth_store::Durability::StrictFullSync, ()),
        Err(Error::Crashed)
    ));
    drop(store);
    let torn_len = std::fs::metadata(&segment).unwrap().len();
    assert_eq!(torn_len, durable_len + 30, "30 bytes of the frame landed");

    let refused = open(fs().stopping_at_op(MediaOp::Truncate, 1, None));
    assert!(matches!(refused, Err(Error::Crashed)));
    assert_eq!(
        std::fs::metadata(&segment).unwrap().len(),
        torn_len,
        "the torn tail must outlive the interrupted open"
    );

    let (store, recovery) = open(fs()).unwrap();
    let report = recovery.report();
    assert_eq!(
        report.epoch.get(),
        4,
        "opens 1 and 2 and the interrupted recovery each reserved an epoch on disk"
    );
    assert_eq!(report.truncated_bytes, 30);
    assert_eq!(std::fs::metadata(&segment).unwrap().len(), durable_len);
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(recovery.records()[0].stamp(), kept.stamp());
    let next = store
        .commit(b"next", worth_store::Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!((next.stamp().epoch().get(), next.lsn().get()), (4, 2));
}

#[test]
fn an_existing_unkeyed_image_installs_one_nonzero_writer_key() {
    use worth_store::{BirthKey, RamDisk, RamMedia, Store, StoreConfig};
    assert!(BirthKey::new([0; 32]).is_none());
    let disk = RamDisk::new();
    let config = StoreConfig::new(worth_id::HomeId::from_bytes([7; 16]));
    let open = |config| Store::open(RamMedia::new(&disk), config).unwrap().0;
    assert!(open(config.clone()).birth_key().unwrap().is_none());
    let key = BirthKey::new([57; 32]).unwrap();
    assert_eq!(format!("{key:?}"), "BirthKey(..)");
    let provided = key.clone();
    let writer = open(
        config
            .clone()
            .with_birth_source(move || Ok(provided.clone())),
    );
    assert_eq!(writer.birth_key().unwrap(), Some(key.clone()));
    drop(writer);
    disk.crash();
    let recovered = open(config.with_birth_source(|| panic!("already provisioned")));
    assert_eq!(recovered.birth_key().unwrap(), Some(key));
}
