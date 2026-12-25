//! Interrupt the same physical repair repeatedly, then mix cuts on one image.
use std::io::ErrorKind;
use worth_store::{
    Durability::StrictFullSync, Error, FaultEffect, FaultPlan, Media, MediaOp, RamDisk, RamMedia,
    Store,
};

use super::quint_traces::{int, itf, same_as_committed};
use crate::{config, open_ram, Landing, ScriptedMedia};

const RETIRED: &str = "wal/0000000000000001.wal";
const TIP: &str = "wal/0000000000000002.wal";
const DEPTHS: [u32; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

/// Fail a real checkpoint after publication, with the first receipt in a page.
fn interrupted_checkpoint() -> RamDisk {
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
        MediaOp::Remove,
        |name| name == RETIRED,
        1,
        None,
    );
    let (store, _) = Store::open(media, config(1)).unwrap();
    let first = store
        .commit(b"first", StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let page = store.pages().write(b"first", &[]).unwrap();
    store.blobs().put(b"indexed").unwrap();
    assert_eq!(store.checkpoint(&[page], first.lsn()), Err(Error::Crashed));
    drop(store);
    disk.crash();
    assert!(disk.contents(RETIRED).is_some());
    assert!(disk.contents(TIP).is_some());
    disk
}

fn finish(disk: &RamDisk, epoch: u32) {
    let (store, recovery) = open_ram(disk, config(1));
    assert_eq!(store.epoch().get(), epoch);
    assert_eq!(recovery.report().checkpoint_lsn.get(), 1);
    assert_eq!(&*store.pages().read(recovery.roots()[0]).unwrap(), b"first");
    assert!(disk.contents(RETIRED).is_none());
    assert!(recovery.records().is_empty());
    let proof = store
        .commit(b"next", StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!((proof.stamp().epoch().get(), proof.lsn().get()), (epoch, 2));
    drop(store);
    disk.crash();
    let (store, again) = open_ram(disk, config(1));
    assert_eq!(store.epoch().get(), epoch + 1);
    assert_eq!(again.records().len(), 1);
    assert_eq!(again.records()[0].stamp(), proof.stamp());
    assert_eq!(again.records()[0].payload(), b"next");
    assert_eq!(&*store.pages().read(again.roots()[0]).unwrap(), b"first");
}

#[test]
fn repeated_header_creation_and_retirement_cuts_keep_the_checkpoint() {
    for depth in DEPTHS {
        for op in [
            MediaOp::Append,
            MediaOp::Remove,
            MediaOp::Sync,
            MediaOp::SyncNamespace,
        ] {
            let disk = interrupted_checkpoint();
            if op == MediaOp::Append {
                // The first attempt replaces a torn last header. After the
                // unlink each retry must discover a missing segment anew.
                RamMedia::new(&disk).truncate(TIP, 7).unwrap();
            }
            for hit in 1..=depth {
                let plan = FaultPlan::crash_at(op, 1, FaultEffect::CrashBefore);
                let result = Store::open(RamMedia::with_faults(&disk, plan), config(1));
                assert!(matches!(result, Err(Error::Crashed)));
                assert_eq!(disk.crashes(), 1 + u64::from(hit));
                assert!(disk.contents(RETIRED).is_some());
                assert_eq!(disk.contents(TIP).is_none(), op == MediaOp::Append);
            }
            finish(
                &disk,
                if matches!(op, MediaOp::SyncNamespace | MediaOp::Sync) {
                    2
                } else {
                    2 + depth
                },
            );
        }
    }
}

#[test]
fn no_space_then_read_failure_preserve_the_cut_and_allow_a_fresh_open() {
    let disk = interrupted_checkpoint();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(|op, name, at| {
        if op == MediaOp::Remove && name == RETIRED && at == Landing::Before {
            return Err(Error::Media {
                op,
                name: name.into(),
                kind: ErrorKind::StorageFull,
                detail: "ENOSPC".into(),
            });
        }
        Ok(())
    });
    let error = Store::open(media, config(1)).err().unwrap();
    assert_eq!(error.spec().code, "STORE_MEDIA");
    assert!(!error.spec().retryable);
    assert!(matches!(
        error,
        Error::Media {
            kind: ErrorKind::StorageFull,
            ..
        }
    ));
    let before = super::acknowledged_wal::image(&disk, "");
    let media = ScriptedMedia::new(RamMedia::new(&disk)).failing_once_at_named(
        MediaOp::Read,
        |name| name == TIP,
        1,
    );
    let error = Store::open(media, config(1)).err().unwrap();
    assert!(matches!(
        error,
        Error::Media {
            op: MediaOp::Read,
            ..
        }
    ));
    assert!(!error.spec().retryable);
    assert_eq!(super::acknowledged_wal::image(&disk, ""), before);
    finish(&disk, 3);
}

fn observed(disk: &RamDisk, op: &str, namespaces: u64) -> Vec<(&'static str, String)> {
    let manifest = disk.contents("manifest").unwrap();
    let epoch = u32::from_le_bytes(manifest[24..28].try_into().unwrap());
    let end = super::formal_vectors::published_covered(disk, &manifest);
    vec![
        ("op", format!("{op:?}")),
        ("epoch", int(epoch.into())),
        ("stale", disk.contents(RETIRED).is_some().to_string()),
        ("end", int(end)),
        ("namespaces", int(namespaces)),
    ]
}

#[test]
fn recursive_recovery_trace_keeps_its_obligations_across_failed_cleanup() {
    let disk = interrupted_checkpoint();
    // A lost index (only a longer scan) leaves the tip adopted unwitnessed:
    // every recovery owes its directory sync until one completes.
    let media = RamMedia::new(&disk);
    media.remove("blobs/segments/0000000000000001.idx").unwrap();
    media.sync_namespace("blobs/segments").unwrap();
    let mut states = vec![observed(&disk, "start", 0)];
    for (label, op, nth) in [
        ("prefix", MediaOp::Sync, 1),
        ("publish", MediaOp::AtomicReplace, 1),
        ("cleanup", MediaOp::Remove, 1),
        ("namespace", MediaOp::SyncNamespace, 2),
    ] {
        let media =
            ScriptedMedia::new(RamMedia::new(&disk)).failing_once_at_named(op, |_| true, nth);
        let counts = media.observer();
        let error = Store::open(media, config(1)).err().unwrap();
        assert!(matches!(error, Error::Media { op: failed, .. } if failed == op));
        disk.crash();
        states.push(observed(&disk, label, counts.snapshot().namespace_syncs));
    }
    let (store, _) = open_ram(&disk, config(1));
    let proof = store
        .commit(b"next", StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    states.push(observed(
        &disk,
        "append",
        store.media_counters().namespace_syncs,
    ));
    drop(store);
    disk.crash();
    let (_, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.records()[0].stamp(), proof.stamp());
    same_as_committed(
        "recursive.itf.json",
        include_str!("../../../../proofs/quint/store/recursive.itf.json"),
        &itf("recursive_recovery", &states),
    );
}

/// Stop *inside* the replacement using its actual proposed bytes. An exit
/// before rename leaves the old epoch. After rename a fresh process sees
/// the new epoch even though power loss could still choose either version.
#[test]
fn process_exits_while_staging_and_renaming_the_reservation_are_repeatable() {
    use std::fs;
    use std::io::Write;
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    };
    use worth_store::FsMedia;

    let dir = crate::scratch_dir("reservation-cuts");
    for depth in DEPTHS {
        for pattern in 0..3 {
            let root = dir.join(format!("{depth}-{pattern}"));
            let device = || FsMedia::open(&root).unwrap();
            let (store, _) = Store::open(device(), config(1)).unwrap();
            let first = store
                .commit(b"first", StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
            drop(store);
            let mut epoch = 1;
            let hits = Arc::new(AtomicU32::new(0));
            for step in 0..depth {
                let renamed = pattern == 1 || (pattern == 2 && step % 2 == 0);
                let path = root.clone();
                let count = hits.clone();
                let media = ScriptedMedia::new(device()).with_payload_hook(Box::new(
                    move |op, name, at, bytes| {
                        if op == MediaOp::AtomicReplace
                            && name == "manifest"
                            && at == Landing::Before
                        {
                            let staged = path.join("manifest.interrupted.tmp");
                            let mut file = fs::File::create(&staged).unwrap();
                            file.write_all(bytes).unwrap();
                            file.sync_all().unwrap();
                            drop(file);
                            if renamed {
                                fs::rename(staged, path.join(name)).unwrap();
                            }
                            count.fetch_add(1, Ordering::Relaxed);
                            return Err(Error::Crashed);
                        }
                        Ok(())
                    },
                ));
                assert!(matches!(Store::open(media, config(1)), Err(Error::Crashed)));
                epoch += u32::from(renamed);
                assert_eq!(root.join("manifest.interrupted.tmp").exists(), !renamed);
            }
            assert_eq!(hits.load(Ordering::Relaxed), depth);
            let (store, recovered) = Store::open(device(), config(1)).unwrap();
            assert_eq!(store.epoch().get(), epoch + 1);
            assert_eq!(recovered.records()[0].stamp(), first.stamp());
            let next = store
                .commit(b"second", StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
            drop(store);
            let (_, again) = Store::open(device(), config(1)).unwrap();
            assert_eq!(again.records().len(), 2);
            for (i, proof) in [first, next].iter().enumerate() {
                assert_eq!(again.records()[i].stamp(), proof.stamp());
                assert_eq!(proof.lsn().get(), i as u64 + 1);
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
