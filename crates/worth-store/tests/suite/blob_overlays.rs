//! An overlay holds the blobs written through it in memory and reads
//! every other blob through to its store, which it never writes.

use std::io::{Read, Seek, SeekFrom};

use worth_store::{MediaCounterSnapshot, RamDisk};

use crate::suite::blob_disk::occurrences;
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
