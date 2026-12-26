//! Durable blob streaming verification and overlay isolation invariants.

use std::io::Cursor;

use worth_store::{
    BlobCharges, BlobId, BlobTransferOffer, Error, Media, RamDisk, RamMedia, ReclaimLimits,
};

use crate::{config, open_ram};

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
fn reused_chunk_is_synced_durably_when_ingested_into_new_object() {
    let disk = RamDisk::new();
    let (receiver, _) = open_ram(&disk, config(85));
    let (sender, _) = open_ram(&RamDisk::new(), config(86));

    let shared = vec![0x77u8; 64 * 1024];
    let mut blob_a = shared.clone();
    blob_a.extend_from_slice(&[0x01; 4096]);
    let mut blob_b = shared;
    blob_b.extend_from_slice(&[0x02; 4096]);

    let id_a = receiver.blobs().put(&blob_a).unwrap();
    let id_b = sender.blobs().put(&blob_b).unwrap();
    let mut refs = BlobCharges::new();
    refs.insert(id_b, blob_b.len() as u64);
    let offer = sender.blobs().export_inventory(&refs).unwrap();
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
    drop(pins);
    receiver.checkpoint(&[], receiver.last_lsn()).unwrap();
    receiver
        .blobs()
        .reclaim_within_budget(&[id_b], ReclaimLimits::new(1024, u64::MAX))
        .unwrap();
    drop(receiver);
    disk.crash();
    let (reopened, _) = open_ram(&disk, config(85));
    assert_eq!(reopened.blobs().read_all(id_b).unwrap(), blob_b);
    assert!(!reopened.blobs().contains(id_a).unwrap());
}
