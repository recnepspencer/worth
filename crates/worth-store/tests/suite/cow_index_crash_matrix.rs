//! Crash-recovery matrix for copy-on-write 4 KiB paged index blocks and
//! checkpointing WAL-retiring replicas across every write/sync/manifest boundary.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_store::{
    BackupCut, BackupRequest, Durability, Error, ExportCursor, Media, MediaOp, PageRef, RamDisk,
    RamMedia, RecoveryLimits, ReplicaBinding, ReplicaConfig, ReplicaStore, Store, StoreSource,
};

use crate::{config, home, open_ram, Landing, ScriptedMedia};

fn seed_cow_home(disk: &RamDisk, tag: u8) -> (PageRef, Vec<PageRef>) {
    let (store, _) = open_ram(disk, config(tag));
    let leaves: Vec<PageRef> = (0..160u32)
        .map(|i| {
            store
                .pages()
                .write(&i.to_le_bytes().repeat(16), &[])
                .unwrap()
        })
        .collect();
    let root1 = store.pages().write(b"v1-root", &leaves).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root1], store.last_lsn()).unwrap();
    (root1, leaves)
}

#[test]
fn cow_index_crash_matrix_recovers_cleanly_at_every_write_sync_and_manifest_boundary() {
    #[derive(Clone, Copy)]
    enum CrashPoint {
        BeforeBlockWrite,
        TornBlockWrite,
        BeforeBlockSync,
        BeforeIndexRoot,
        BeforeManifestSwap,
        AfterManifestSwap,
    }

    let cases = [
        ("before_block_write", CrashPoint::BeforeBlockWrite, false),
        ("torn_block_write", CrashPoint::TornBlockWrite, false),
        ("before_block_sync", CrashPoint::BeforeBlockSync, false),
        ("before_index_root", CrashPoint::BeforeIndexRoot, false),
        (
            "before_manifest_swap",
            CrashPoint::BeforeManifestSwap,
            false,
        ),
        ("after_manifest_swap", CrashPoint::AfterManifestSwap, true),
    ];

    for (idx, (label, point, expect_new_root)) in cases.into_iter().enumerate() {
        let tag = 90 + idx as u8;
        let disk = RamDisk::new();
        let (root1, leaves) = seed_cow_home(&disk, tag);

        let armed = Arc::new(AtomicBool::new(false));
        let hook_armed = Arc::clone(&armed);
        let scripted = match point {
            CrashPoint::TornBlockWrite => ScriptedMedia::new(RamMedia::new(&disk))
                .stopping_at_named(
                    MediaOp::Write,
                    |n| n.starts_with("pages/blocks-"),
                    1,
                    Some(128),
                ),
            CrashPoint::BeforeBlockWrite
            | CrashPoint::BeforeBlockSync
            | CrashPoint::BeforeIndexRoot
            | CrashPoint::BeforeManifestSwap
            | CrashPoint::AfterManifestSwap => {
                ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
                    if !hook_armed.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    let hit = match point {
                        CrashPoint::BeforeBlockWrite => {
                            at == Landing::Before
                                && op == MediaOp::Write
                                && name.starts_with("pages/blocks-")
                        }
                        CrashPoint::BeforeBlockSync => {
                            at == Landing::Before
                                && op == MediaOp::Sync
                                && name.starts_with("pages/blocks-")
                        }
                        CrashPoint::BeforeIndexRoot => {
                            at == Landing::Before
                                && op == MediaOp::AtomicReplace
                                && name.starts_with("pages/index-")
                        }
                        CrashPoint::BeforeManifestSwap => {
                            at == Landing::Before
                                && op == MediaOp::AtomicReplace
                                && name == "manifest"
                        }
                        CrashPoint::AfterManifestSwap => {
                            at == Landing::After
                                && op == MediaOp::AtomicReplace
                                && name == "manifest"
                        }
                        CrashPoint::TornBlockWrite => false,
                    };
                    if hit {
                        return Err(Error::Crashed);
                    }
                    Ok(())
                })
            }
        };

        let (store, _) = Store::open(scripted, config(tag)).unwrap();
        let extra = store.pages().write(b"v2-extra", &[]).unwrap();
        let root2 = store.pages().write(b"v2-root", &[root1, extra]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        armed.store(true, Ordering::SeqCst);
        let err = store.checkpoint(&[root2], store.last_lsn()).unwrap_err();
        assert!(matches!(err, Error::Crashed), "{label}: got {err:?}");
        drop(store);
        disk.crash();

        // Recover and verify complete page & child integrity + unpublished index sweep.
        let (reopened, rec) = open_ram(&disk, config(tag));
        let indexes: Vec<String> = RamMedia::new(&disk)
            .list("pages")
            .unwrap()
            .into_iter()
            .filter(|n| n.starts_with("index-"))
            .collect();
        assert_eq!(
            indexes.len(),
            1,
            "{label}: stale index not swept: {indexes:?}"
        );

        if expect_new_root {
            assert_eq!(rec.roots(), &[root2], "{label}");
            assert_eq!(&*reopened.pages().read(root2).unwrap(), b"v2-root");
            assert_eq!(&*reopened.pages().read(extra).unwrap(), b"v2-extra");
            assert_eq!(
                reopened.pages().children(root2).unwrap(),
                vec![root1, extra]
            );
        } else {
            assert_eq!(rec.roots(), &[root1], "{label}");
            assert_eq!(&*reopened.pages().read(root1).unwrap(), b"v1-root");
        }
        // Every leaf from v1 remains intact across every crash point.
        for (i, &leaf) in leaves.iter().enumerate() {
            assert_eq!(
                &*reopened.pages().read(leaf).unwrap(),
                &(i as u32).to_le_bytes().repeat(16),
                "{label}: leaf {i}"
            );
        }

        // Subsequent checkpoint after recovery succeeds cleanly.
        let root3 = reopened
            .pages()
            .write(b"v3-root", &[rec.roots()[0]])
            .unwrap();
        drop(
            reopened
                .commit(b"c3", Durability::StrictFullSync, ())
                .unwrap(),
        );
        reopened.checkpoint(&[root3], reopened.last_lsn()).unwrap();
        drop(reopened);
        let (final_store, final_rec) = open_ram(&disk, config(tag));
        assert_eq!(final_rec.roots(), &[root3]);
        assert_eq!(&*final_store.pages().read(root3).unwrap(), b"v3-root");
    }
}

#[test]
fn replica_checkpoint_crash_before_and_after_manifest_swap_recovers_without_losing_wal() {
    let binding = ReplicaBinding {
        lineage: [1; 32],
        release: [2; 32],
        member: [3; 32],
        generation: 1,
        channel: [4; 32],
        authority: [5; 32],
    };

    for (label, crash_landing, expect_advanced) in [
        ("replica_ckpt_before_manifest", Landing::Before, false),
        ("replica_ckpt_after_manifest", Landing::After, true),
    ] {
        let (primary, _) = open_ram(&RamDisk::new(), config(97));
        drop(
            primary
                .commit(b"base", Durability::StrictFullSync, ())
                .unwrap(),
        );
        let req = BackupRequest {
            attempt: binding.channel,
            deployment: [9; 32],
            limits: RecoveryLimits::default(),
        };
        let (mut cursor, base) = ExportCursor::base_part(&primary, binding, req, |dst, r| {
            let mut parts = dst.begin(r)?;
            let top = parts.page(b"base-root", &[])?;
            parts.finish(
                &primary.covered_range(u64::MAX)?,
                BackupCut {
                    home: home(97),
                    lineage: binding.lineage,
                    release: binding.release,
                    declarations: [6; 32],
                    generation: 1,
                    through: primary.last_lsn().get(),
                    epoch: primary.epoch().get(),
                    incarnation: 1,
                    authority_floor: 0,
                    main: worth_id::CommitId::from_bytes([7; 32]),
                },
                top,
            )
        })
        .unwrap();

        let disk = RamDisk::new();
        let cfg = config(97)
            .with_segment_bytes(4096)
            .with_replica(ReplicaConfig::new().checkpoint_every_records(20));
        let (mut replica, _) = ReplicaStore::open(
            StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
            cfg.clone(),
            binding,
        )
        .unwrap();
        replica
            .install(&base.into_bytes(), [1; 32], |_| Ok::<_, Error>(()))
            .unwrap();
        let base_point = replica.point().unwrap();
        cursor.resume(base_point).unwrap();

        for i in 0..25u32 {
            let payload = format!("replica-rec-{i:03}-padding-0123456789abcdef").into_bytes();
            drop(
                primary
                    .commit(&payload, Durability::StrictFullSync, ())
                    .unwrap(),
            );
            let pkt = primary
                .covered_range(u64::MAX)
                .unwrap()
                .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(Default::default()))
                .unwrap()
                .unwrap();
            let pt = pkt.point();
            replica
                .receive(&pkt.into_bytes(), [2; 32], |_| {
                    Ok::<_, Error>(((), Default::default()))
                })
                .unwrap();
            cursor.resume(pt).unwrap();
        }
        let durable_point = replica.point().unwrap();
        drop(replica);

        // Reopen with crash injected around manifest swap during replica checkpoint.
        let armed = Arc::new(AtomicBool::new(false));
        let hook_armed = Arc::clone(&armed);
        let scripted = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
            if hook_armed.load(Ordering::SeqCst)
                && op == MediaOp::AtomicReplace
                && name == "manifest"
                && at == crash_landing
            {
                return Err(Error::Crashed);
            }
            Ok(())
        });
        let (mut replica, records) = ReplicaStore::open(
            StoreSource::Shared(Arc::new(scripted)),
            cfg.clone(),
            binding,
        )
        .unwrap();
        assert_eq!(records.len(), 25);
        armed.store(true, Ordering::SeqCst);
        let err = replica
            .checkpoint_state(|pages, _| Ok::<_, Error>(vec![pages.write(b"ckpt-25", &[])?]))
            .unwrap_err();
        assert!(matches!(err, Error::Crashed), "{label}: {err:?}");
        drop(replica);
        disk.crash();

        // Recover: either old base + all 25 WAL records intact, or new base + 0 WAL records + retired WAL swept.
        let (reopened, recovered) = ReplicaStore::open(
            StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
            cfg,
            binding,
        )
        .unwrap();
        assert_eq!(reopened.point(), Some(durable_point), "{label}");
        if expect_advanced {
            assert_eq!(reopened.base(), Some(durable_point), "{label}");
            assert!(
                recovered.is_empty(),
                "{label}: expected 0 tail records after ckpt"
            );
            let (reader, roots) = reopened.checkpoint();
            assert_eq!(&*reader.read(roots[0]).unwrap(), b"ckpt-25", "{label}");
            let wal_count = RamMedia::new(&disk).list("wal").unwrap().len();
            assert_eq!(
                wal_count, 1,
                "{label}: retired WAL segments must be swept on restart"
            );
        } else {
            assert_eq!(reopened.base(), Some(base_point), "{label}");
            assert_eq!(
                recovered.len(),
                25,
                "{label}: pre-checkpoint WAL must never be retired before manifest swap"
            );
            let (reader, roots) = reopened.checkpoint();
            assert_eq!(&*reader.read(roots[0]).unwrap(), b"base-root", "{label}");
        }
    }
}
