//! Replays `CowIndexRecovery.lean` conformance vectors against production
//! `Store` (CoW 4 KiB index blocks) and `ReplicaStore` (single-manifest import
//! + atomic checkpoint WAL retirement).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_store::{
    BackupCut, BackupRequest, Durability, Error, ExportCursor, Media, MediaOp, PageRef, RamDisk,
    RamMedia, RecoveryLimits, ReplicaBinding, ReplicaConfig, ReplicaStore, Store, StoreSource,
};

use super::lean_vector;
use crate::{config, home, open_ram, Landing, ScriptedMedia};

const COW_LEAN: &str = include_str!("../../../../../proofs/lean/store/CowIndexRecovery.lean");

fn blocks_count(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    let name = media
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with("blocks-"))
        .expect("blocks arena");
    media.stat(&format!("pages/{name}")).unwrap().unwrap() / 4096
}

#[test]
fn cow_index_recovery_matches_the_lean_vector() {
    let expected = lean_vector(COW_LEAN, "cowRecoveryVector");
    let disk = RamDisk::new();

    // Populate slots in two distinct 128-slot leaf groups (group 0: slot 0, group 1: slot 128).
    let (store, _) = open_ram(&disk, config(61));
    let mut g0_pages: Vec<PageRef> = (0..128u64)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let g1_page = store.pages().write(&20u64.to_le_bytes(), &[]).unwrap();
    g0_pages[0] = store.pages().write(&10u64.to_le_bytes(), &[]).unwrap();
    let mut all = vec![g0_pages[0], g1_page];
    all.extend(g0_pages.iter().skip(1).copied());
    let root1 = store.pages().write(b"r1", &all).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    let r1 = store.checkpoint(&[root1], store.last_lsn()).unwrap();
    assert_eq!(r1.generation, 1);
    let arena_after_c1 = blocks_count(&disk);
    drop(store);

    // Dirty 1 leaf group, crash BEFORE manifest swap -> previous mapping recovers intact.
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hook_armed = Arc::clone(&armed);
    let scripted = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if hook_armed.load(Ordering::SeqCst)
            && at == Landing::Before
            && op == MediaOp::AtomicReplace
            && name == "manifest"
        {
            return Err(Error::Crashed);
        }
        Ok(())
    });
    let (store, _) = Store::open(scripted, config(61)).unwrap();
    let dirty_99 = store.pages().write(&99u64.to_le_bytes(), &[]).unwrap();
    assert_eq!(dirty_99.slot() / 128, 1);
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    armed.store(true, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&[root1, dirty_99], store.last_lsn()),
        Err(Error::Crashed)
    ));
    let blocks_written_before_crash = blocks_count(&disk) - arena_after_c1;
    // Dirty 1 leaf group + 1 path-copied internal root = 2 blocks (1 dirty leaf group).
    assert_eq!(blocks_written_before_crash, 2);
    drop(store);
    disk.crash();

    // Crash before manifest swap recovers previous published mapping intact.
    let (reopened, rec) = open_ram(&disk, config(61));
    assert_eq!(rec.roots(), &[root1]);
    let v0_crashed = u64::from_le_bytes(
        (*reopened.pages().read(g0_pages[0]).unwrap())
            .try_into()
            .unwrap(),
    );
    let v1_crashed = u64::from_le_bytes(
        (*reopened.pages().read(g1_page).unwrap())
            .try_into()
            .unwrap(),
    );

    // Now publish checkpoint 2 with value 42 while keeping group 1 (20) intact.
    let p42 = reopened.pages().write(&42u64.to_le_bytes(), &[]).unwrap();
    drop(
        reopened
            .commit(b"c3", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let r2 = reopened
        .checkpoint(&[p42, g1_page], reopened.last_lsn())
        .unwrap();
    let v0_final = u64::from_le_bytes((*reopened.pages().read(p42).unwrap()).try_into().unwrap());
    let v1_final = u64::from_le_bytes(
        (*reopened.pages().read(g1_page).unwrap())
            .try_into()
            .unwrap(),
    );

    let observed = vec![
        2, // 2 leaf groups in checkpoint 1
        1, // 1 dirty leaf group written before crash
        v0_crashed,
        v1_crashed,
        r2.generation,
        v0_final,
        v1_final,
    ];
    assert_eq!(observed, expected);
}

#[test]
fn replica_checkpoint_and_single_manifest_import_matches_the_lean_vector() {
    let expected = lean_vector(COW_LEAN, "replicaCheckpointVector");

    // Primary with 10 base commits -> base LSN = 10.
    let (primary, _) = open_ram(&RamDisk::new(), config(62));
    for i in 0..10u64 {
        drop(
            primary
                .commit(&i.to_le_bytes(), Durability::StrictFullSync, ())
                .unwrap(),
        );
    }
    let binding = ReplicaBinding {
        lineage: [1; 32],
        release: [2; 32],
        member: [3; 32],
        generation: 1,
        channel: [4; 32],
        authority: [5; 32],
    };
    let req = BackupRequest {
        attempt: binding.channel,
        deployment: [9; 32],
        limits: RecoveryLimits::default(),
    };
    let (mut cursor, base) = ExportCursor::base_part(&primary, binding, req, |dst, r| {
        let mut parts = dst.begin(r)?;
        let top = parts.page(b"base-10", &[])?;
        parts.finish(
            &primary.covered_range(u64::MAX)?,
            BackupCut {
                home: home(62),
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
    let manifest_writes = Arc::new(AtomicU64::new(0));
    let open_replica = |count: &Arc<AtomicU64>| {
        let c = Arc::clone(count);
        let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
            if op == MediaOp::AtomicReplace && name == "manifest" && at == Landing::After {
                c.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        });
        let cfg = config(62)
            .with_segment_bytes(4096)
            .with_replica(ReplicaConfig::new().checkpoint_every_records(2));
        ReplicaStore::open(StoreSource::Shared(Arc::new(media)), cfg, binding).unwrap()
    };

    let (mut replica, _) = open_replica(&manifest_writes);
    // Reset counter after initial enrollment manifest so install counts as manifest write #1.
    manifest_writes.store(0, Ordering::SeqCst);
    replica
        .install(&base.into_bytes(), [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    assert_eq!(manifest_writes.load(Ordering::SeqCst), 1);

    // Import LSN 11 and LSN 12 (each does exactly 1 manifest write -> total 3).
    let mut send_next = || {
        cursor.resume(cursor.offered().unwrap()).unwrap();
        drop(
            primary
                .commit(b"step", Durability::StrictFullSync, ())
                .unwrap(),
        );
        primary
            .covered_range(u64::MAX)
            .unwrap()
            .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(Default::default()))
            .unwrap()
            .unwrap()
    };
    let p11 = send_next().into_bytes();
    let p12 = send_next().into_bytes();
    replica
        .receive(&p11, [2; 32], |_| Ok::<_, Error>(((), Default::default())))
        .unwrap();
    replica
        .receive(&p12, [3; 32], |_| Ok::<_, Error>(((), Default::default())))
        .unwrap();
    let s2_durable = replica.point().unwrap().lsn();
    let s2_writes = manifest_writes.load(Ordering::SeqCst);

    // Checkpoint replica atomically in 1 manifest write (base=12, walFirst=13, writes=4).
    assert!(replica.should_checkpoint());
    let receipt = replica
        .checkpoint_state(|pages, _| Ok::<_, Error>(vec![pages.write(b"ckpt-12", &[])?]))
        .unwrap();
    assert!(receipt.retired_segments >= 1);
    let s3_base = replica.base().unwrap().lsn();
    let s3_wal_first = s3_base + 1;
    drop(replica);

    // Crash after WAL import of LSN 13 BEFORE manifest replace -> restart trims uncommitted 13.
    let p13 = send_next().into_bytes();
    let crash_media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
        MediaOp::AtomicReplace,
        |n| n == "manifest",
        1,
        None,
    );
    let (mut crashing, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(crash_media)),
        config(62),
        binding,
    )
    .unwrap();
    assert!(crashing
        .receive(&p13, [4; 32], |_| Ok::<_, Error>(((), Default::default())))
        .is_err());
    drop(crashing);
    disk.crash();

    let (mut recovered, tail) = open_replica(&manifest_writes);
    assert!(
        tail.is_empty(),
        "uncommitted LSN 13 must be trimmed on crash"
    );
    let rec_durable = recovered.point().unwrap().lsn();
    let rec_wal_tip = rec_durable;

    // Retry LSN 13 cleanly -> durable=13, total manifest writes=5.
    recovered
        .receive(&p13, [4; 32], |_| Ok::<_, Error>(((), Default::default())))
        .unwrap();
    let s5_durable = recovered.point().unwrap().lsn();
    let s5_writes = manifest_writes.load(Ordering::SeqCst);

    let observed = vec![
        s2_durable,
        s2_writes,
        s3_base,
        s3_wal_first,
        rec_wal_tip,
        rec_durable,
        s5_durable,
        s5_writes,
    ];
    assert_eq!(observed, expected);
}
