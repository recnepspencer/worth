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
