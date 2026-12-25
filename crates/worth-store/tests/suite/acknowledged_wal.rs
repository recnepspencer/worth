//! The last durable cohort survives a crash or makes recovery refuse.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use worth_store::{
    crc32c, Commit, Durability, Error, Lsn, Media, MediaOp, RamDisk, RamMedia, Store,
};

use crate::{config, open_ram, Landing, ScriptedMedia};

const WAL: &str = "wal/0000000000000001.wal";

pub(super) fn image(disk: &RamDisk, dir: &str) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for leaf in RamMedia::new(disk).list(dir).unwrap() {
        let path = if dir.is_empty() {
            leaf
        } else {
            format!("{dir}/{leaf}")
        };
        if let Some(bytes) = disk.contents(&path) {
            files.push((path, bytes));
        } else {
            files.extend(image(disk, &path));
        }
    }
    files
}

pub(super) fn refuses_unchanged(disk: &RamDisk) {
    let before = image(disk, "");
    for _ in 0..2 {
        let result = Store::open(RamMedia::new(disk), config(1));
        assert!(
            matches!(result, Err(Error::Corrupt { .. })),
            "{:?}",
            result.err()
        );
        assert_eq!(image(disk, ""), before);
    }
}

fn strict(store: &Store, bytes: &[u8]) -> worth_store::DurablyCommitted<()> {
    store
        .commit(bytes, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap()
}

fn damage(disk: &RamDisk, name: &str, byte: u8) {
    let bytes = disk.contents(name).unwrap();
    let at = bytes.windows(64).position(|w| w == [byte; 64]).unwrap() + 17;
    assert!(disk.corrupt(name, at, &[bytes[at] ^ 1]));
}

#[test]
fn damage_anywhere_in_three_strict_records_preserves_the_entire_image() {
    for byte in [2, 1, 3] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        for n in 1..=3_u8 {
            let proof = store
                .commit(&[n; 64], Durability::StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
            assert_eq!(proof.lsn().get(), u64::from(n));
        }
        drop(store);
        damage(&disk, WAL, byte);
        if byte == 2 {
            assert!(disk.contents(WAL).unwrap().ends_with(&[3; 64]));
        }
        refuses_unchanged(&disk);
    }
}

#[test]
fn a_missing_whole_frame_or_last_segment_cannot_shorten_a_rolled_log() {
    for remove_segment in [true, false] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1).with_segment_bytes(4096));
        for n in [1, 2] {
            store
                .commit(&[n; 3000], Durability::StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
        }
        let last = "wal/0000000000000002.wal";
        let before = disk.contents(last).unwrap().len();
        store
            .commit(&[3; 64], Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        drop(store);
        let media = RamMedia::new(&disk);
        if remove_segment {
            media.remove(last).unwrap();
        } else {
            media.truncate(last, before as u64).unwrap();
        }
        refuses_unchanged(&disk);
    }
}

#[test]
fn a_trailing_checkpoint_protects_the_whole_sealed_suffix_and_later_receipts() {
    for later in [false, true] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let root = store.pages().write(b"checkpoint", &[]).unwrap();
        let first = store
            .commit(b"one", Durability::StrictFullSync, ())
            .unwrap();
        let Commit::Pending(second) = store.commit(&[2; 64], Durability::MemoryOnly, ()).unwrap()
        else {
            panic!()
        };
        store.checkpoint(&[root], first.lsn()).unwrap();
        let sealed = store.media_counters();
        store.make_durable(second).unwrap();
        assert_eq!(store.media_counters(), sealed);
        if later {
            store
                .commit(&[3; 64], Durability::StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
        }
        drop(store);
        if later {
            damage(&disk, "wal/0000000000000002.wal", 3);
        } else {
            damage(&disk, WAL, 2);
        }
        refuses_unchanged(&disk);
    }
}

#[test]
fn barrier_receipts_and_pending_upgrades_protect_their_frames() {
    for tier in [
        Durability::BarrierSync,
        Durability::MemoryOnly,
        Durability::CheckpointSync,
    ] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let commit = store.commit(&[4; 64], tier, ()).unwrap();
        let proof = match commit {
            Commit::Durable(proof) => {
                assert_eq!(tier, Durability::BarrierSync);
                proof
            }
            Commit::Pending(pending) => store.make_durable(pending).unwrap(),
        };
        assert_eq!(proof.lsn().get(), 1);
        drop(store);
        damage(&disk, WAL, 4);
        refuses_unchanged(&disk);
    }
}

#[test]
fn losing_the_publication_reply_never_mints_a_proof_or_reopens_the_fuse() {
    for at in [Landing::Before, Landing::After] {
        for upgrade in [true, false] {
            let disk = RamDisk::new();
            let armed = Arc::new(AtomicBool::new(false));
            let stop = armed.clone();
            let media =
                ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, landing| {
                    if name == "durable_tail"
                        && op == MediaOp::Write
                        && landing == at
                        && stop.swap(false, Ordering::SeqCst)
                    {
                        return Err(Error::Media {
                            op,
                            name: name.into(),
                            kind: std::io::ErrorKind::Other,
                            detail: "lost publication".into(),
                        });
                    }
                    Ok(())
                });
            let (store, _) = Store::open(media, config(1)).unwrap();
            let first = strict(&store, b"first");
            let previous = disk.contents("durable_tail").unwrap();
            armed.store(true, Ordering::SeqCst);
            let result = if upgrade {
                let Commit::Pending(pending) =
                    store.commit(b"second", Durability::MemoryOnly, ()).unwrap()
                else {
                    panic!()
                };
                store.make_durable(pending).map(drop)
            } else {
                store
                    .commit(b"second", Durability::StrictFullSync, ())
                    .map(drop)
            };
            assert!(matches!(
                result,
                Err(Error::Media {
                    op: MediaOp::Write,
                    ..
                })
            ));
            assert_eq!(
                disk.contents("durable_tail").unwrap() == previous,
                at == Landing::Before
            );
            assert!(matches!(
                store.commit(b"x", Durability::MemoryOnly, ()),
                Err(Error::Poisoned)
            ));
            drop(store);
            disk.crash();
            let (_, recovery) = open_ram(&disk, config(1));
            assert_eq!(recovery.records()[0].stamp(), first.stamp());
            assert_eq!(recovery.records()[1].payload(), b"second");
        }
    }
}

#[test]
fn a_writer_syncing_during_checkpoint_publication_preserves_both_updates() {
    let disk = RamDisk::new();
    let entered = Arc::new(Barrier::new(2));
    let gate = entered.clone();
    let appended = Arc::new(Barrier::new(2));
    let other = appended.clone();
    let armed = Arc::new(AtomicBool::new(false));
    let publishing = armed.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if !publishing.load(Ordering::SeqCst) {
            return Ok(());
        }
        if name == "manifest" && at == Landing::Before {
            gate.wait();
            other.wait();
            publishing.store(false, Ordering::SeqCst);
        } else if op == MediaOp::Append && name.starts_with("wal/") && at == Landing::After {
            appended.wait();
        }
        Ok(())
    });
    let (store, _) = Store::open(media, config(1)).unwrap();
    let root = store.pages().write(b"root", &[]).unwrap();
    armed.store(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        scope.spawn(|| store.checkpoint(&[root], Lsn::ZERO).unwrap());
        entered.wait();
        store
            .commit(&[5; 64], Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    });
    drop(store);
    damage(&disk, WAL, 5);
    refuses_unchanged(&disk);
    assert!(disk.corrupt(WAL, 40 + 24 + 17, &[5]));
    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(&*store.pages().read(recovery.roots()[0]).unwrap(), b"root");
    assert_eq!(recovery.records()[0].payload(), &[5; 64]);
}

#[test]
fn a_checksummed_manifest_without_a_durable_floor_is_unsupported() {
    let disk = RamDisk::new();
    drop(open_ram(&disk, config(1)));
    let mut old = disk.contents("manifest").unwrap();
    assert_eq!(&old[..8], b"WRSTMAN3");
    old[..8].copy_from_slice(b"WRSTMAN1");
    old.remove(80); // no role tag in the precut layout
    old.drain(36..44);
    old.truncate(old.len() - 4);
    old.extend(crc32c(&old).to_le_bytes());
    RamMedia::new(&disk)
        .atomic_replace("manifest", &old)
        .unwrap();
    refuses_unchanged(&disk);
}

/// A process exit after staging and rename, before directory sync, is
/// distinct from either endpoint of RamMedia's atomic replacement.
#[test]
fn exiting_inside_receipt_publication_keeps_the_prior_proof() {
    use worth_store::FsMedia;
    const CHILD: &str = "WORTH_RECEIPT_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let armed = Arc::new(AtomicBool::new(false));
        let stop = armed.clone();
        let media = ScriptedMedia::new(FsMedia::open(&dir).unwrap()).with_payload_hook(Box::new(
            move |op, name, at, bytes| {
                if (op, name, at) == (MediaOp::Write, "durable_tail", Landing::Before)
                    && stop.load(Ordering::Acquire)
                {
                    use std::io::{Seek, SeekFrom, Write};
                    let path = std::path::Path::new(&dir).join("durable_tail");
                    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
                    file.seek(SeekFrom::Start(64)).unwrap();
                    // Write only a torn prefix of slot 1 and exit before sync.
                    file.write_all(&bytes[..24]).unwrap();
                    std::process::exit(43);
                }
                Ok(())
            },
        ));
        let (store, _) = Store::open(media, config(1)).unwrap();
        let proof = strict(&store, b"proved");
        assert_eq!(proof.lsn().get(), 1);
        armed.store(true, Ordering::Release);
        let _ = store.commit(b"unknown", Durability::StrictFullSync, ());
        panic!("publication did not reach durable_tail write");
    }
    let dir = crate::scratch_dir("receipt-rename");
    let test_name =
        "suite::acknowledged_wal::exiting_inside_receipt_publication_keeps_the_prior_proof";
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test_name])
        .env(CHILD, &dir)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(43));
    let tail = std::fs::read(dir.join("durable_tail")).unwrap();
    // Slot 0 remains intact with durable_through == 1 despite torn slot 1.
    assert_eq!(&tail[0..8], b"WRSTAIL1");
    assert_eq!(tail[40..48], 1_u64.to_le_bytes());
    let (_, recovery) = Store::open(FsMedia::open(&dir).unwrap(), config(1)).unwrap();
    assert_eq!(recovery.records().len(), 2);
    assert_eq!(recovery.records()[0].payload(), b"proved");
    assert_eq!(recovery.records()[1].payload(), b"unknown");
}

#[test]
fn a_seed_with_no_successor_refuses_before_any_publication() {
    use worth_id::{CommitSeq, RecoveryEpoch, Stamp};

    for (epoch, seq) in [(0, u64::MAX), (u32::MAX, 1)] {
        let disk = RamDisk::new();
        let floor = Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq));
        let result = Store::open_above(
            worth_store::StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
            config(1),
            floor,
        );
        assert!(matches!(result, Err(Error::Exhausted)));
        assert!(image(&disk, "").is_empty());
    }
}

#[test]
fn interrupted_header_recreation_keeps_the_checkpoint_and_next_stamp() {
    use worth_store::{FaultEffect, FaultPlan};
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let first = strict(&store, b"saved");
    let root = store.pages().write(b"saved", &[]).unwrap();
    store.checkpoint(&[root], first.lsn()).unwrap();
    drop(store);
    RamMedia::new(&disk)
        .truncate("wal/0000000000000002.wal", 10)
        .unwrap();
    let mut cuts = 0;
    for (op, effect, depth) in [
        (MediaOp::Remove, FaultEffect::CrashBefore, 128),
        (MediaOp::Remove, FaultEffect::CrashAfter, 1),
        (MediaOp::SyncNamespace, FaultEffect::CrashBefore, 128),
        (MediaOp::SyncNamespace, FaultEffect::CrashAfter, 1),
    ] {
        for _ in 0..depth {
            let media = RamMedia::with_faults(&disk, FaultPlan::crash_at(op, 1, effect));
            assert!(matches!(Store::open(media, config(1)), Err(Error::Crashed)));
            cuts += 1;
        }
    }
    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(store.epoch().get(), 2 + cuts);
    assert_eq!(recovery.report().checkpoint_lsn, first.lsn());
    assert_eq!(&*store.pages().read(recovery.roots()[0]).unwrap(), b"saved");
    let next = strict(&store, b"next");
    assert_eq!(next.lsn().get(), 2);
    drop(store);
    disk.crash();
    let (_, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(recovery.records()[0].stamp(), next.stamp());
}
