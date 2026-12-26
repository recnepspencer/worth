//! Adversarial tests for Phase 4B replica checkpointing (5,000 commits across
//! multiple checkpoints, bounded WAL segments, single manifest write per commit,
//! fast tail-only restart) and `have/need` direct chunk streaming (`<= 1.05x`
//! new bytes, `0` bytes for already-present chunks).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_store::{
    BackupCut, BackupRequest, BlobCharges, BlobTransferNeed, BlobTransferOffer, Durability, Error,
    ExportCursor, Media, MediaOp, RamDisk, RamMedia, RecoveryLimits, ReplicaBinding, ReplicaConfig,
    ReplicaStore, Store, StoreSource,
};

use crate::{config, home, open_ram, Landing, ScriptedMedia};

fn replica_binding() -> ReplicaBinding {
    ReplicaBinding {
        lineage: [11; 32],
        release: [22; 32],
        member: [33; 32],
        generation: 1,
        channel: [44; 32],
        authority: [55; 32],
    }
}

fn export_base(primary: &Store, tag: u8, binding: ReplicaBinding) -> (ExportCursor, Vec<u8>) {
    let req = BackupRequest {
        attempt: binding.channel,
        deployment: [99; 32],
        limits: RecoveryLimits::default(),
    };
    let (cursor, transfer) = ExportCursor::base_part(primary, binding, req, |dst, r| {
        let mut parts = dst.begin(r)?;
        let top = parts.page(b"replica-base", &[])?;
        parts.finish(
            &primary.covered_range(u64::MAX)?,
            BackupCut {
                home: home(tag),
                lineage: binding.lineage,
                release: binding.release,
                declarations: [66; 32],
                generation: 1,
                through: primary.last_lsn().get(),
                epoch: primary.epoch().get(),
                incarnation: 1,
                authority_floor: 0,
                main: worth_id::CommitId::from_bytes([77; 32]),
            },
            top,
        )
    })
    .unwrap();
    (cursor, transfer.into_bytes())
}

#[test]
fn replica_imports_5000_commits_with_bounded_wal_single_manifest_write_and_fast_restart() {
    let primary_disk = RamDisk::new();
    let (primary, _) = open_ram(&primary_disk, config(81).with_segment_bytes(16 << 10));
    drop(
        primary
            .commit(b"seed-0", Durability::StrictFullSync, ())
            .unwrap(),
    );

    let binding = replica_binding();
    let (mut cursor, base_packet) = export_base(&primary, 81, binding);

    let replica_disk = RamDisk::new();
    let manifest_replaces = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&manifest_replaces);
    let media = ScriptedMedia::new(RamMedia::new(&replica_disk)).with_hook(move |op, name, at| {
        if op == MediaOp::AtomicReplace && name == "manifest" && at == Landing::After {
            counter.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    });
    let replica_cfg = config(81)
        .with_segment_bytes(4096)
        .with_replica(ReplicaConfig::new().checkpoint_every_records(500));
    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(media)),
        replica_cfg.clone(),
        binding,
    )
    .unwrap();
    replica
        .install(&base_packet, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(replica.point().unwrap()).unwrap();

    let total_commits = 5_000u64;
    let post_tail = 7u64;
    let mut checkpoints = 0usize;
    let mut max_wal_segments = 0usize;

    for i in 1..=(total_commits + post_tail) {
        let payload = format!("commit-{i:05}-padding-for-wal-roll-0123456789abcdef").into_bytes();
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
        let point = pkt.point();

        let before_manifest = manifest_replaces.load(Ordering::SeqCst);
        let applied = replica
            .receive(&pkt.into_bytes(), [2; 32], |r| {
                Ok::<_, Error>((r.lsn().get(), Default::default()))
            })
            .unwrap();
        assert_eq!(applied, Some(point.lsn()));
        let manifest_delta = manifest_replaces.load(Ordering::SeqCst) - before_manifest;
        assert_eq!(
            manifest_delta, 1,
            "commit {i}: expected exactly 1 manifest replace per import, got {manifest_delta}"
        );
        cursor.resume(point).unwrap();

        if replica.should_checkpoint() {
            let ckpt_before = manifest_replaces.load(Ordering::SeqCst);
            let label = format!("ckpt-{i}").into_bytes();
            let receipt = replica
                .checkpoint_state(|pages| Ok::<_, Error>(vec![pages.write(&label, &[])?]))
                .unwrap();
            assert_eq!(
                manifest_replaces.load(Ordering::SeqCst) - ckpt_before,
                1,
                "replica checkpoint must advance base atomically in 1 manifest replace"
            );
            assert!(receipt.retired_segments >= 1);
            assert_eq!(replica.base(), replica.point());
            assert_eq!(replica.records_since_checkpoint(), 0);
            checkpoints += 1;
        }

        let wal_files = RamMedia::new(&replica_disk).list("wal").unwrap().len();
        max_wal_segments = max_wal_segments.max(wal_files);
    }

    assert_eq!(
        checkpoints, 10,
        "5,000 commits / 500 cadence = 10 checkpoints"
    );
    assert!(
        max_wal_segments <= 16,
        "WAL segments grew unboundedly on checkpointing replica: peak {max_wal_segments}"
    );
    let final_point = replica.point().unwrap();
    drop(replica);
    replica_disk.crash();

    // Fast restart replays ONLY the 7 post-checkpoint tail records (NOT 5,007!).
    let (reopened, recovered_tail) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&replica_disk))),
        replica_cfg,
        binding,
    )
    .unwrap();
    assert_eq!(reopened.point(), Some(final_point));
    assert_eq!(
        reopened.base().unwrap().lsn(),
        1 + total_commits,
        "continuity base must equal last checkpointed LSN"
    );
    assert_eq!(
        recovered_tail.len() as u64,
        post_tail,
        "restart must replay only the {post_tail} post-checkpoint tail records"
    );
    let (reader, roots) = reopened.checkpoint();
    assert_eq!(&*reader.read(roots[0]).unwrap(), b"ckpt-5000");
    assert!(recovered_tail
        .last()
        .unwrap()
        .payload()
        .starts_with(b"commit-05007"));
}

#[test]
fn have_need_direct_chunk_streaming_writes_within_1_05x_and_zero_bytes_for_present_chunks() {
    let (sender, _) = open_ram(&RamDisk::new(), config(82));
    drop(
        sender
            .commit(b"seed", Durability::StrictFullSync, ())
            .unwrap(),
    );

    // Build 8 distinct 64 KiB chunks (512 KiB total logical payload).
    let chunks: Vec<Vec<u8>> = (0..8u8)
        .map(|idx| {
            (0..65_536usize)
                .map(|j| idx.wrapping_mul(31).wrapping_add((j % 251) as u8))
                .collect()
        })
        .collect();
    let blob_a_bytes: Vec<u8> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
    let blob_a = sender.blobs().put(&blob_a_bytes).unwrap();
    let logical_a = blob_a_bytes.len() as u64;

    let binding = replica_binding();
    let (mut cursor, base_packet) = export_base(&sender, 82, binding);
    let receiver_disk = RamDisk::new();
    let receiver_media = Arc::new(RamMedia::new(&receiver_disk));
    let observer = receiver_media.observer();
    let (mut replica, _) =
        ReplicaStore::open(StoreSource::Shared(receiver_media), config(82), binding).unwrap();
    replica
        .install(&base_packet, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(replica.point().unwrap()).unwrap();

    // Helper: runs the full authenticated `have/need` extension handshake and
    // returns `(wire_bytes_sent, receiver_media_bytes_written, planned_missing_chunks)`.
    let deliver_with_blobs = |sender: &Store,
                              cursor: &mut ExportCursor,
                              replica: &mut ReplicaStore,
                              refs: &BlobCharges,
                              offer: &BlobTransferOffer,
                              token: [u8; 32]|
     -> (u64, u64, usize) {
        let before = observer.snapshot();
        let mut wire_bytes = 0u64;
        let mut planned_missing = None;
        loop {
            let pkt = sender
                .covered_range(u64::MAX)
                .unwrap()
                .replica_extension_part(cursor, |_| Ok::<_, Error>(refs.clone()))
                .unwrap()
                .unwrap();
            let raw = pkt.into_bytes();
            wire_bytes += raw.len() as u64;
            let applied = replica
                .receive(&raw, token, |_| Ok::<_, Error>(((), refs.clone())))
                .unwrap();
            let resume = replica.resume().unwrap().unwrap();
            if resume.need.is_some() {
                let need = replica.plan_blob_receive(offer).unwrap();
                let roundtrip = BlobTransferNeed::from_bytes(&need.to_bytes().unwrap()).unwrap();
                assert_eq!(roundtrip, need);
                planned_missing = Some(roundtrip.missing_chunks());
            }
            cursor.resume_with(&resume).unwrap();
            if applied.is_some() {
                let written = observer.snapshot().since(&before).write_bytes;
                return (wire_bytes, written, planned_missing.unwrap());
            }
        }
    };

    // 1. Cold transfer of 512 KiB blob: <= 1.05x wire bytes AND <= 1.05x media writes.
    let refs_a: BlobCharges = [(blob_a, logical_a)].into();
    let offer_a = sender.blobs().export_inventory(&refs_a).unwrap();
    let offer_a_roundtrip = BlobTransferOffer::from_bytes(&offer_a.to_bytes().unwrap()).unwrap();
    assert_eq!(offer_a_roundtrip, offer_a);

    drop(
        sender
            .commit(b"c-cold", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let (wire_a, written_a, missing_a) = deliver_with_blobs(
        &sender,
        &mut cursor,
        &mut replica,
        &refs_a,
        &offer_a_roundtrip,
        [2; 32],
    );
    assert_eq!(missing_a, 8);
    assert!(
        wire_a * 100 <= logical_a * 105,
        "cold wire bytes exceeded 1.05x: wire={wire_a} vs logical={logical_a}"
    );
    assert!(
        written_a * 100 <= logical_a * 105,
        "cold receiver media writes exceeded 1.05x (scratch restaging regression!): \
         written={written_a} vs logical={logical_a}"
    );
    assert_eq!(
        replica.checkpoint().0.read_blob(blob_a).unwrap(),
        blob_a_bytes
    );

    // 2. Repeated transfer of already-present blob: 0 chunk bytes sent or written!
    drop(
        sender
            .commit(b"c-repeat", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let (wire_repeat, written_repeat, missing_repeat) = deliver_with_blobs(
        &sender,
        &mut cursor,
        &mut replica,
        &refs_a,
        &offer_a,
        [3; 32],
    );
    assert_eq!(missing_repeat, 0);
    assert!(
        wire_repeat < 2048,
        "repeated transfer must send 0 chunk bytes (only framing/manifest), sent {wire_repeat}"
    );
    assert!(
        written_repeat < 4096,
        "repeated transfer must write 0 chunk bytes (only WAL+manifest), wrote {written_repeat}"
    );

    // 3. New blob sharing 6 of 8 chunks with blob_a + 2 brand-new 64 KiB chunks:
    //    transfers and writes ONLY the 2 new chunks (0 bytes for the 6 shared chunks).
    let mut blob_b_bytes: Vec<u8> = chunks[..6].iter().flat_map(|c| c.iter().copied()).collect();
    for extra in [101u8, 102u8] {
        blob_b_bytes
            .extend((0..65_536usize).map(|j| extra.wrapping_mul(17).wrapping_add((j % 199) as u8)));
    }
    let blob_b = sender.blobs().put(&blob_b_bytes).unwrap();
    let refs_b: BlobCharges = [(blob_b, blob_b_bytes.len() as u64)].into();
    let offer_b = sender.blobs().export_inventory(&refs_b).unwrap();
    let new_logical = 2 * 65_536u64;
    drop(
        sender
            .commit(b"c-delta", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let (wire_b, written_b, missing_b) = deliver_with_blobs(
        &sender,
        &mut cursor,
        &mut replica,
        &refs_b,
        &offer_b,
        [4; 32],
    );
    assert_eq!(
        missing_b, 2,
        "only the 2 new chunks should be requested; 6 shared chunks must transfer 0 bytes"
    );
    assert!(
        wire_b * 100 <= new_logical * 105,
        "delta wire bytes exceeded 1.05x new bytes: wire={wire_b} vs new={new_logical}"
    );
    assert!(
        written_b * 100 <= new_logical * 105,
        "delta receiver writes exceeded 1.05x new bytes: written={written_b} vs new={new_logical}"
    );
    assert_eq!(
        replica.checkpoint().0.read_blob(blob_b).unwrap(),
        blob_b_bytes
    );
}
