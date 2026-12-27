//! Durable blob streaming verification and overlay isolation invariants.

use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use worth_store::{
    BlobCharges, BlobId, BlobTransferOffer, Error, Media, MediaOp, RamDisk, RamMedia,
    ReclaimLimits, Store,
};

use crate::{config, open_ram, Landing, ScriptedMedia};

#[test]
fn overlay_blob_streaming_and_copy_fail_closed_without_mutating_backing_store() {
    let disk = RamDisk::new();
    let (backing, _) = open_ram(&disk, config(81).with_blob_segment_bytes(128 << 10));
    let original = vec![0xA5u8; 90 << 10];
    let kept = backing.blobs().put(&original).unwrap();

    let (sender, _) = open_ram(&RamDisk::new(), config(82));
    let extra_bytes = vec![0x5Au8; 90 << 10];
    let extra_id = sender.blobs().put(&extra_bytes).unwrap();
    let mut refs = BlobCharges::new();
    refs.insert(extra_id, extra_bytes.len() as u64);
    let offer = sender.blobs().export_inventory(&refs).unwrap();

    let overlay = backing.blobs().overlay();
    assert!(matches!(
        overlay.plan_receive(&offer),
        Err(Error::InvalidConfig { .. })
    ));
    let need = backing.blobs().plan_receive(&offer).unwrap();
    let mut wire = Vec::new();
    sender
        .blobs()
        .stream_needed(&offer, &need, &mut |b| {
            wire.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        overlay.ingest_stream(&offer, &need, &mut Cursor::new(&wire)),
        Err(Error::InvalidConfig { .. })
    ));
    assert!(matches!(
        sender.blobs().copy_blobs([extra_id], &overlay),
        Err(Error::InvalidConfig { .. })
    ));
    drop(overlay);
    drop(backing);
    let (reopened, _) = open_ram(&disk, config(81).with_blob_segment_bytes(128 << 10));
    assert_eq!(reopened.blobs().read_all(kept).unwrap(), original);
}

#[test]
fn stream_ingest_rejects_non_canonical_chunk_boundaries_and_corrupt_reused_chunks() {
    let disk = RamDisk::new();
    let (receiver, _) = open_ram(&disk, config(83));
    let (sender, _) = open_ram(&RamDisk::new(), config(84));

    // 100 B interior chunk + 64 KiB chunk violates canonical 64 KiB chunking.
    let short = vec![0x11u8; 100];
    let full = vec![0x22u8; 64 * 1024];
    let mut combined = short.clone();
    combined.extend_from_slice(&full);
    let whole_id = BlobId::from_bytes({
        use sha2::{Digest, Sha256};
        Sha256::digest(&combined).into()
    });
    let short_cid: [u8; 32] = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&short).into()
    };
    let full_cid: [u8; 32] = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&full).into()
    };
    let mut offer_bytes = Vec::new();
    offer_bytes.extend_from_slice(b"WBOFFER1");
    offer_bytes.extend_from_slice(&1u32.to_le_bytes());
    offer_bytes.extend_from_slice(&whole_id.to_bytes());
    offer_bytes.extend_from_slice(&(combined.len() as u64).to_le_bytes());
    offer_bytes.extend_from_slice(&2u32.to_le_bytes());
    offer_bytes.extend_from_slice(&short_cid);
    offer_bytes.extend_from_slice(&full_cid);
    let bad_offer = BlobTransferOffer::from_bytes(&offer_bytes).unwrap();
    let need = receiver.blobs().plan_receive(&bad_offer).unwrap();
    assert_eq!(need.missing_chunks(), 2);
    let mut wire = Vec::new();
    wire.extend_from_slice(&2u32.to_le_bytes());
    let mut pairs = [(short_cid, &short), (full_cid, &full)];
    pairs.sort_by_key(|(id, _)| *id);
    for (cid, body) in pairs {
        wire.extend_from_slice(&cid);
        wire.extend_from_slice(&(body.len() as u32).to_le_bytes());
        wire.extend_from_slice(body);
    }
    assert!(matches!(
        receiver
            .blobs()
            .ingest_stream(&bad_offer, &need, &mut Cursor::new(&wire)),
        Err(Error::Corrupt { .. })
    ));
    assert!(!receiver.blobs().contains(whole_id).unwrap());

    // Corrupt a reused chunk on disk: 0-byte re-ingest must verify & fail closed.
    let disk2 = RamDisk::new();
    let (receiver2, _) = open_ram(&disk2, config(83));
    let valid_bytes = vec![0x33u8; 80 << 10];
    let valid_id = sender.blobs().put(&valid_bytes).unwrap();
    assert_eq!(receiver2.blobs().put(&valid_bytes).unwrap(), valid_id);
    let mut refs = BlobCharges::new();
    refs.insert(valid_id, valid_bytes.len() as u64);
    let offer = sender.blobs().export_inventory(&refs).unwrap();
    let need_zero = receiver2.blobs().plan_receive(&offer).unwrap();
    assert!(need_zero.is_empty());

    let media = RamMedia::new(&disk2);
    let seg = media
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .find(|n| n.ends_with(".seg"))
        .unwrap();
    let seg_path = format!("blobs/segments/{seg}");
    let mut byte = media.read_range(&seg_path, 128, 1).unwrap();
    byte[0] ^= 0xFF;
    media.write_at(&seg_path, 128, &byte).unwrap();
    assert!(matches!(
        receiver2
            .blobs()
            .ingest_stream(&offer, &need_zero, &mut Cursor::new(&[][..])),
        Err(Error::ChunkCorrupt { .. } | Error::Corrupt { .. })
    ));
}

#[test]
fn unsynced_reused_chunk_is_synced_durably_before_stream_ingest_returns() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let abort_writer = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let f_armed = Arc::clone(&armed);
    let f_abort = Arc::clone(&abort_writer);
    let b_in = Arc::clone(&entered);
    let b_out = Arc::clone(&release);
    // Park Thread A BEFORE syncing segment 1 (holding stripe 1 only). Because
    // segment_bytes = 70 KiB, chunk 0 (64 KiB) landed in segment 1 and `shared`
    // (64 KiB) rolled into segment 2 — indexed, genuinely UNSYNCED, stripe 2 free.
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::Sync
            && name.ends_with("0000000000000001.seg")
            && f_armed.swap(false, Ordering::SeqCst)
        {
            b_in.wait();
            b_out.wait();
            if f_abort.load(Ordering::SeqCst) {
                return Err(Error::Crashed);
            }
        }
        Ok(())
    });
    let cfg = config(85)
        .with_blob_segment_bytes(128 << 10)
        .with_blob_batch_bytes(192 << 10);
    let (receiver, _) = Store::open(media, cfg.clone()).unwrap();
    let receiver = Arc::new(receiver);
    let (sender, _) = open_ram(&RamDisk::new(), config(86));

    let extra_c0: Vec<u8> = (0..(64 * 1024usize))
        .map(|i| ((i * 7) & 0xFF) as u8)
        .collect();
    let extra_c1: Vec<u8> = (0..(64 * 1024usize))
        .map(|i| ((i * 11) & 0xFF) as u8)
        .collect();
    let shared: Vec<u8> = (0..(64 * 1024usize))
        .map(|i| (((i * 13) ^ 0x55) & 0xFF) as u8)
        .collect();
    // Full 64 KiB tail forces `ingest_stream` to roll to a brand-new segment past
    // the 128 KiB segment ceiling, keeping `shared` in its own distinct unsynced
    // segment so syncing only the new tail/object segment would lose `shared`.
    let mut blob_b = shared.clone();
    blob_b.extend((0..(64 * 1024usize)).map(|i| (((i * 19) ^ 0xA3) & 0xFF) as u8));
    let id_b = sender.blobs().put(&blob_b).unwrap();
    let refs: BlobCharges = [(id_b, blob_b.len() as u64)].into();
    let offer = sender.blobs().export_inventory(&refs).unwrap();

    // Thread A appends [extra_c0, extra_c1, shared] across distinct 128 KiB segments
    // and parks BEFORE syncing segment 1 (leaving `shared`'s segment unsynced).
    armed.store(true, Ordering::SeqCst);
    let r_writer = Arc::clone(&receiver);
    let writer_thread = std::thread::spawn(move || {
        let mut w = r_writer.blobs().writer().unwrap();
        w.push(&extra_c0).unwrap();
        w.push(&extra_c1).unwrap();
        w.push(&shared)
    });
    entered.wait();

    let segs_before = RamMedia::new(&disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".seg"))
        .count();
    // `shared` is in receiver's index (unsynced in its own segment); plan_receive skips it.
    let need = receiver.blobs().plan_receive(&offer).unwrap();
    assert_eq!(need.missing_chunks(), 1);
    let mut wire = Vec::new();
    sender
        .blobs()
        .stream_needed(&offer, &need, &mut |b| {
            wire.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
    let pins = receiver
        .blobs()
        .ingest_stream(&offer, &need, &mut Cursor::new(&wire))
        .unwrap();
    assert_eq!(pins.len(), 1);
    drop(pins);
    let segs_after = RamMedia::new(&disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".seg"))
        .count();
    assert!(
        segs_after > segs_before,
        "new 64 KiB tail must roll into a separate segment from unsynced reused chunk ({segs_before} -> {segs_after})"
    );

    // Abort Thread A BEFORE it can ever sync seg 1 or seg 2, then crash immediately
    // (no checkpoint!). Only `ingest_stream`'s own reused-chunk sync can save `shared`.
    abort_writer.store(true, Ordering::SeqCst);
    release.wait();
    assert!(writer_thread.join().unwrap().is_err());
    drop(receiver);
    disk.crash();

    let (reopened, _) = open_ram(&disk, cfg);
    assert_eq!(reopened.blobs().read_all(id_b).unwrap(), blob_b);
}

#[test]
fn stream_ingest_rechecks_and_pins_live_object_after_concurrent_gc() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let reads_seen = Arc::new(AtomicU64::new(0));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let f_armed = Arc::clone(&armed);
    let f_reads = Arc::clone(&reads_seen);
    let b_in = Arc::clone(&entered);
    let b_out = Arc::clone(&release);
    // The 1st segment read inside `commit_offer` is `held_matches` (under lock);
    // the 2nd is `checked_chunk` (outside the blob state lock), where concurrent
    // GC can legally delete the existing object record before `commit_verified`.
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::Read
            && name.starts_with("blobs/segments/")
            && f_armed.load(Ordering::SeqCst)
            && f_reads.fetch_add(1, Ordering::SeqCst) == 1
        {
            f_armed.store(false, Ordering::SeqCst);
            b_in.wait();
            b_out.wait();
        }
        Ok(())
    });
    let (receiver, _) = Store::open(media, config(87)).unwrap();
    let receiver = Arc::new(receiver);
    let (sender, _) = open_ram(&RamDisk::new(), config(88));

    let payload = vec![0x99u8; 80 << 10];
    let id = sender.blobs().put(&payload).unwrap();
    assert_eq!(receiver.blobs().put(&payload).unwrap(), id);
    receiver.checkpoint(&[], receiver.last_lsn()).unwrap();
    let refs: BlobCharges = [(id, payload.len() as u64)].into();
    let offer = sender.blobs().export_inventory(&refs).unwrap();
    let need = receiver.blobs().plan_receive(&offer).unwrap();
    assert!(need.is_empty());

    // Park `commit_offer`'s reused-chunk read; run GC deleting `id`'s object record
    // while chunks stay leased under `open.pending`; verify atomic re-insert + pin.
    armed.store(true, Ordering::SeqCst);
    let r_ingest = Arc::clone(&receiver);
    let offer_c = offer.clone();
    let ingest = std::thread::spawn(move || {
        r_ingest
            .blobs()
            .ingest_stream(&offer_c, &need, &mut Cursor::new(&[][..]))
    });
    entered.wait();
    let report = receiver
        .blobs()
        .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
        .unwrap();
    assert_eq!(report.objects_removed, 1);
    assert_eq!(report.chunks_removed, 0);
    release.wait();

    let pins = ingest.join().unwrap().unwrap();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].id(), id);
    assert_eq!(receiver.blobs().read_all(id).unwrap(), payload);
    drop(pins);
    drop(receiver);
    disk.crash();
    let (reopened, _) = open_ram(&disk, config(87));
    assert_eq!(reopened.blobs().read_all(id).unwrap(), payload);
}

#[test]
fn blob_read_view_refuses_corrupt_chunks_without_quarantining_media_or_index() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(89));
    let (dst, _) = open_ram(&RamDisk::new(), config(90));
    let data = vec![0x5Cu8; 70 << 10];
    let id = store.blobs().put(&data).unwrap();
    let media = RamMedia::new(&disk);
    let seg = media
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .find(|n| n.ends_with(".seg"))
        .unwrap();
    let seg_path = format!("blobs/segments/{seg}");
    let mut byte = media.read_range(&seg_path, 128, 1).unwrap();
    byte[0] ^= 0xFF;
    media.write_at(&seg_path, 128, &byte).unwrap();

    let view = store.blobs().read_view();
    assert!(matches!(view.read_all(id), Err(Error::ChunkCorrupt { .. })));
    let mut reader = view.reader(id).unwrap();
    let mut buf = Vec::new();
    assert!(reader.read_to_end(&mut buf).is_err());
    assert!(matches!(
        view.copy_blobs([id], dst.blobs()),
        Err(Error::ChunkCorrupt { .. })
    ));
    assert!(media.list("blobs/quarantine").unwrap().is_empty());
    assert!(!store.blobs().chunk_digests().is_empty());
}
