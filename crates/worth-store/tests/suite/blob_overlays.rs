//! An overlay holds the blobs written through it in memory and reads
//! every other blob through to its store, which it never writes until it
//! is flushed there.

use std::io::{Read, Seek, SeekFrom};

use worth_store::{Error, MediaCounterSnapshot, RamDisk};

use crate::suite::blob_disk::{locate, occurrences};
use crate::{config, open_ram, Seed};

#[test]
fn an_overlay_reads_its_store_through_and_keeps_its_own_blobs_off_the_media() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let committed = Seed::new(3).bytes(150_000);
    let kept = store.blobs().put(&committed).unwrap();
    let counted = store.media_counters();
    let overlay = store.blobs().overlay();
    assert!(overlay.contains(kept).unwrap());
    assert_eq!(overlay.read_all(kept).unwrap(), committed);
    let mut reader = overlay.reader(kept).unwrap();
    let mut window = [0; 16];
    reader.seek(SeekFrom::Start(70_000)).unwrap();
    reader.read_exact(&mut window).unwrap();
    assert_eq!(window, committed[70_000..70_016]);
    let speculative = Seed::new(4).bytes(100_000);
    let held = overlay.put(&speculative).unwrap();
    let shared = overlay.put(&committed).unwrap();
    assert_eq!(shared, kept);
    assert_eq!(overlay.read_all(held).unwrap(), speculative);
    assert_eq!(overlay.read_all(kept).unwrap(), committed);
    assert!(!store.blobs().contains(held).unwrap());
    assert!(store.blobs().read_all(held).is_err());
    for chunk in speculative.chunks(64 << 10) {
        assert!(occurrences(&disk, chunk).is_empty());
    }
    drop(overlay);
    let unchanged = store.media_counters();
    let writes = |counters| MediaCounterSnapshot {
        reads: 0,
        read_bytes: 0,
        ..counters
    };
    assert_eq!(writes(unchanged), writes(counted));
    assert_eq!(store.blobs().read_all(kept).unwrap(), committed);
}

#[test]
fn an_overlay_refuses_a_rotted_chunk_beneath_it_without_quarantining_it() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let bytes = Seed::new(5).bytes(150_000);
    let blob = store.blobs().put(&bytes).unwrap();
    let second = &bytes[64 << 10..128 << 10];
    let (segment, at) = locate(&disk, &second[..64]);
    assert!(disk.corrupt(&segment, at + 100, b"rot"));
    let counted = store.media_counters();
    let overlay = store.blobs().overlay();
    let corrupt = |read: Result<Vec<u8>, Error>| {
        assert!(matches!(read, Err(Error::ChunkCorrupt { .. })), "{read:?}");
    };
    corrupt(overlay.read_all(blob));
    let mut window = Vec::new();
    let streamed = overlay.reader(blob).unwrap().read_to_end(&mut window);
    assert!(streamed.is_err());
    assert!(!overlay.verify(blob).unwrap());
    drop(overlay);
    let writes = |counters| MediaCounterSnapshot {
        reads: 0,
        read_bytes: 0,
        ..counters
    };
    assert_eq!(writes(store.media_counters()), writes(counted));
    assert_eq!(store.blobs().inventory().unwrap().quarantined, 0);
    corrupt(store.blobs().read_all(blob));
    assert_eq!(store.blobs().inventory().unwrap().quarantined, 1);
}

#[test]
fn a_flushed_overlay_stores_its_blobs_durably_under_the_same_ids() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let committed = Seed::new(6).bytes(1_000);
    let kept = store.blobs().put(&committed).unwrap();
    assert!(matches!(
        store.blobs().flush_overlay(),
        Err(Error::InvalidConfig { .. })
    ));
    let counted = store.media_counters();
    assert!(store.blobs().overlay().flush_overlay().unwrap().is_empty());
    assert_eq!(store.media_counters(), counted);
    let overlay = store.blobs().overlay();
    let spanning = Seed::new(7).bytes(150_000);
    let held = [
        overlay.put(&spanning).unwrap(),
        overlay.put(&committed).unwrap(),
    ];
    assert_eq!(held[1], kept);
    let pins = overlay.flush_overlay().unwrap();
    let mut pinned: Vec<_> = pins.iter().map(|pin| pin.id()).collect();
    let mut expected = held.to_vec();
    pinned.sort();
    expected.sort();
    assert_eq!(pinned, expected);
    drop((pins, overlay, store));
    disk.crash();
    let (store, _) = open_ram(&disk, config(1));
    assert_eq!(store.blobs().read_all(held[0]).unwrap(), spanning);
    assert_eq!(store.blobs().read_all(kept).unwrap(), committed);
}

#[test]
fn flush_spills_syncs_unsynced_deduped_blob_before_returning() {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;
    use worth_store::{BlobId, MediaOp, RamMedia, Store};

    let payload = Seed::new(11).bytes(90_000);
    let expected = BlobId::from_bytes(Sha256::digest(&payload).into());

    // Part 1: Writer B deduplicating against Writer A's unsynced blob must wait
    // for the segment sync (serialized by FusedMedia) before returning Ok.
    let disk = RamDisk::new();
    let parked = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let arm_first = Arc::new(AtomicBool::new(true));
    let (p_hook, r_hook, f_hook) = (parked.clone(), release.clone(), arm_first.clone());
    let media = crate::ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::Sync
            && name.starts_with("blobs/segments/")
            && at == crate::Landing::Before
            && f_hook.swap(false, Ordering::SeqCst)
        {
            p_hook.wait();
            r_hook.wait();
        }
        Ok(())
    });
    let store = Arc::new(Store::open(media, config(1)).unwrap().0);

    let writer_a_store = store.clone();
    let writer_a_bytes = payload.clone();
    let writer_a = std::thread::spawn(move || {
        writer_a_store
            .blobs()
            .flush_spills(&[], &[(expected, &writer_a_bytes)])
            .unwrap()
    });
    parked.wait();

    let (b_tx, b_rx) = channel();
    let writer_b_store = store.clone();
    let writer_b_bytes = payload.clone();
    let writer_b = std::thread::spawn(move || {
        let res = writer_b_store
            .blobs()
            .flush_spills(&[], &[(expected, &writer_b_bytes)])
            .map(|pins| pins.into_iter().map(|p| p.id()).collect::<Vec<_>>());
        let _ = b_tx.send(res);
    });
    assert_eq!(
        b_rx.recv_timeout(Duration::from_millis(50)),
        Err(RecvTimeoutError::Timeout),
        "Writer B must not return before Writer A's unsynced deduped blob is durable"
    );

    release.wait();
    let pins_a = writer_a.join().unwrap();
    let ids_b = b_rx.recv().unwrap().unwrap();
    writer_b.join().unwrap();
    assert_eq!(pins_a.len(), 1);
    assert_eq!(ids_b, vec![expected]);
    drop((pins_a, store));

    disk.crash();
    let (reopened, _) = open_ram(&disk, config(1));
    assert_eq!(reopened.blobs().read_all(expected).unwrap(), payload);

    // Part 2: If Writer A's segment sync fails with an I/O error, Writer B must
    // observe the fused failure and refuse rather than acknowledging an undurable blob.
    let disk2 = RamDisk::new();
    let parked2 = Arc::new(Barrier::new(2));
    let release2 = Arc::new(Barrier::new(2));
    let media2 = crate::ScriptedMedia::new(RamMedia::new(&disk2))
        .failing_once_at_named(MediaOp::Sync, |n| n.starts_with("blobs/segments/"), 1)
        .holding_the_failure(parked2.clone(), release2.clone());
    let store2 = Arc::new(Store::open(media2, config(2)).unwrap().0);

    let a2_store = store2.clone();
    let a2_bytes = payload.clone();
    let a2 = std::thread::spawn(move || {
        a2_store
            .blobs()
            .flush_spills(&[], &[(expected, &a2_bytes)])
            .map(|pins| pins.len())
    });
    parked2.wait();

    let (b2_tx, b2_rx) = channel();
    let b2_store = store2.clone();
    let b2_bytes = payload.clone();
    let b2 = std::thread::spawn(move || {
        let res = b2_store
            .blobs()
            .flush_spills(&[], &[(expected, &b2_bytes)])
            .map(|pins| pins.len());
        let _ = b2_tx.send(res);
    });
    assert_eq!(
        b2_rx.recv_timeout(Duration::from_millis(50)),
        Err(RecvTimeoutError::Timeout),
        "Writer B must block on the unsynced deduped segment behind Writer A"
    );

    release2.wait();
    assert!(a2.join().unwrap().is_err());
    let b2_res = b2_rx.recv().unwrap();
    b2.join().unwrap();
    assert!(
        b2_res.is_err(),
        "Writer B must refuse when Writer A's deduped blob sync fails, got {b2_res:?}"
    );
}
