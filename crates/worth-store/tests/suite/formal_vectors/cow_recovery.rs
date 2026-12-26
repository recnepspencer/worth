//! Replays `CowIndexRecovery.lean` conformance vectors against production
//! `Store` (CoW 4 KiB index blocks) and `ReplicaStore` (single-manifest import
//! and atomic checkpoint WAL retirement), measuring every reported value
//! directly from on-disk index blocks, cold-reopened pages, and retained WAL files.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_store::{
    BackupCut, BackupRequest, Durability, Error, ExportCursor, Media, MediaOp, PageRef, RamDisk,
    RamMedia, RecoveryLimits, ReplicaBinding, ReplicaConfig, ReplicaStore, Store, StoreSource,
};

use super::lean_vector;
use crate::{config, home, open_ram, Landing, ScriptedMedia};

const COW_LEAN: &str = include_str!("../../../../../proofs/lean/store/CowIndexRecovery.lean");

fn latest_index_slot_count(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    let mut indexes: Vec<String> = media
        .list("pages")
        .unwrap()
        .into_iter()
        .filter(|n| n.starts_with("index-"))
        .collect();
    indexes.sort();
    let latest = indexes.last().expect("index root");
    let hdr = media.read_range(&format!("pages/{latest}"), 0, 96).unwrap();
    assert_eq!(&hdr[..8], b"WRSTPIX3");
    // `WRSTPIX3` header layout: magic(8) + slot_count(8) at offset 8..16.
    u64::from_le_bytes(hdr[8..16].try_into().unwrap())
}

fn leaf_block_count(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    let name = media
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with("blocks-"))
        .expect("blocks arena");
    let path = format!("pages/{name}");
    let total = media.stat(&path).unwrap().unwrap();
    let blocks = total / 4096;
    let mut leaves = 0u64;
    for i in 0..blocks {
        let blk = media.read_range(&path, i * 4096, 4).unwrap();
        if blk == b"WIBL" {
            leaves += 1;
        }
    }
    leaves
}

/// Independently scans every retained `WRSTWAL1` segment file on `disk`,
/// returning `(segment_names, lowest_segment_first_lsn, highest_frame_lsn)`.
fn inspect_wal_segments_on_disk(disk: &RamDisk) -> (Vec<String>, Option<u64>, Option<u64>) {
    let media = RamMedia::new(disk);
    let mut names = media.list("wal").unwrap();
    names.sort();
    let mut min_first_lsn: Option<u64> = None;
    let mut max_frame_lsn: Option<u64> = None;
    for name in &names {
        let path = format!("wal/{name}");
        let len = media.stat(&path).unwrap().unwrap();
        if len < 40 {
            continue;
        }
        let raw = media
            .read_range(&path, 0, usize::try_from(len).unwrap())
            .unwrap();
        assert_eq!(&raw[..8], b"WRSTWAL1");
        let first_lsn = u64::from_le_bytes(raw[24..32].try_into().unwrap());
        min_first_lsn = Some(min_first_lsn.map_or(first_lsn, |cur| cur.min(first_lsn)));
        let mut pos = 40usize;
        while pos + 24 <= raw.len() {
            let payload_len = u32::from_le_bytes(raw[pos..pos + 4].try_into().unwrap());
            let lsn = u64::from_le_bytes(raw[pos + 8..pos + 16].try_into().unwrap());
            let frame_len = 24usize + usize::try_from(payload_len).unwrap();
            if pos + frame_len > raw.len() {
                break;
            }
            max_frame_lsn = Some(max_frame_lsn.map_or(lsn, |cur| cur.max(lsn)));
            pos += frame_len;
        }
    }
    (names, min_first_lsn, max_frame_lsn)
}

#[test]
fn cow_index_recovery_matches_the_lean_vector() {
    let expected = lean_vector(COW_LEAN, "cowRecoveryVector");
    let disk = RamDisk::new();

    // Populate two distinct 128-slot leaf groups:
    // - Group 0: slot 0 holds value 10 (`g0_page`), slot 1 is unlinked and reclaimed
    //   into free hints at checkpoint 1 so later dirty writes reuse group 0 (slot 1),
    //   and slots 2..128 hold fillers.
    // - Group 1: slot 128 holds value 20 (`g1_page`), slot 129 holds `root1`.
    let (store, _) = open_ram(&disk, config(61));
    let g0_page = store.pages().write(&10u64.to_le_bytes(), &[]).unwrap();
    let spare_g0 = store.pages().write(b"spare", &[]).unwrap();
    let fillers: Vec<PageRef> = (2..128u64)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let g1_page = store.pages().write(&20u64.to_le_bytes(), &[]).unwrap();
    assert_eq!(g0_page.slot() / 128, 0);
    assert_eq!(spare_g0.slot() / 128, 0);
    assert_eq!(g1_page.slot() / 128, 1);
    let mut all = vec![g0_page, g1_page];
    all.extend(fillers);
    let root1 = store.pages().write(b"r1", &all).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    let r1 = store.reclaim_pages(&[root1], store.last_lsn()).unwrap();
    assert_eq!(r1.generation, 1);
    assert_eq!(r1.retired_pages, 1);
    let leaf_groups_after_c1 = latest_index_slot_count(&disk).div_ceil(128);
    let leaves_after_c1 = leaf_block_count(&disk);
    assert_eq!(leaf_groups_after_c1, leaves_after_c1);
    drop(store);

    // Dirty group 0 only (group 1 untouched), crash BEFORE manifest swap -> previous
    // mapping recovers intact (matches `CowIndexRecovery.lean:270`).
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
    assert_eq!(
        dirty_99.slot() / 128,
        0,
        "dirty write must land in group 0 while group 1 stays untouched"
    );
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    armed.store(true, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&[root1, dirty_99], store.last_lsn()),
        Err(Error::Crashed)
    ));
    let dirty_leaves_written_before_crash = leaf_block_count(&disk) - leaves_after_c1;
    drop(store);
    disk.crash();

    // Crash before manifest swap recovers previous published mapping intact.
    let (reopened, rec) = open_ram(&disk, config(61));
    assert_eq!(rec.roots(), &[root1]);
    let v0_crashed = u64::from_le_bytes(
        (*reopened.pages().read(g0_page).unwrap())
            .try_into()
            .unwrap(),
    );
    let v1_crashed = u64::from_le_bytes(
        (*reopened.pages().read(g1_page).unwrap())
            .try_into()
            .unwrap(),
    );

    // Publish checkpoint 2 mutating group 0 to 42 while keeping group 1 (20)
    // untouched, then crash and cold-reopen before reading the final mapping.
    let p42 = reopened.pages().write(&42u64.to_le_bytes(), &[]).unwrap();
    assert_eq!(
        p42.slot() / 128,
        0,
        "checkpoint 2 update must land in group 0 while group 1 stays untouched"
    );
    drop(
        reopened
            .commit(b"c3", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let r2 = reopened
        .checkpoint(&[p42, g1_page], reopened.last_lsn())
        .unwrap();
    drop(reopened);
    disk.crash();

    let (cold, cold_rec) = open_ram(&disk, config(61));
    assert_eq!(cold_rec.roots(), &[p42, g1_page]);
    let v0_final = u64::from_le_bytes((*cold.pages().read(p42).unwrap()).try_into().unwrap());
    let v1_final = u64::from_le_bytes((*cold.pages().read(g1_page).unwrap()).try_into().unwrap());

    let observed = vec![
        leaf_groups_after_c1,
        dirty_leaves_written_before_crash,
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

    // Checkpoint replica atomically in 1 manifest write, then verify directly on
    // disk that every pre-checkpoint WAL segment was retired.
    assert!(replica.should_checkpoint());
    let receipt = replica
        .checkpoint_state(|pages| Ok::<_, Error>(vec![pages.write(b"ckpt-12", &[])?]))
        .unwrap();
    assert!(receipt.retired_segments >= 1);
    let s3_base = replica.base().unwrap().lsn();
    let (wal_files_after_ckpt, min_first_after_ckpt, max_after_ckpt) =
        inspect_wal_segments_on_disk(&disk);
    assert!(
        max_after_ckpt.is_none(),
        "no pre-checkpoint WAL frames may remain after retirement: {wal_files_after_ckpt:?}"
    );
    let s3_wal_first = min_first_after_ckpt.expect("live post-checkpoint WAL segment header");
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
    let (_, _, wal_max_after_recovery) = inspect_wal_segments_on_disk(&disk);
    assert!(
        wal_max_after_recovery.is_none(),
        "uncommitted WAL frame 13 must not remain in retained WAL files after recovery"
    );
    let rec_durable = recovered.point().unwrap().lsn();
    let rec_wal_tip = wal_max_after_recovery.unwrap_or(recovered.base().unwrap().lsn());

    // Retry LSN 13 cleanly -> verify on disk that LSN 13 lands in the post-checkpoint WAL segment.
    recovered
        .receive(&p13, [4; 32], |_| Ok::<_, Error>(((), Default::default())))
        .unwrap();
    let (_, min_first_after_retry, wal_max_after_retry) = inspect_wal_segments_on_disk(&disk);
    assert_eq!(min_first_after_retry, Some(s3_wal_first));
    assert_eq!(wal_max_after_retry, Some(13));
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
