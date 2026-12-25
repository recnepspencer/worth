//! Crash-recovery and multi-writer ordering proofs for post-sync sealed
//! segment `.idx` persistence and buffered segment tail scanning.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use worth_store::{Error, Media, MediaOp, RamDisk, RamMedia, Store, StoreConfig};

use crate::suite::blob_disk::{is_segment, segment_files};
use crate::suite::blob_segment_compaction::CHUNK;
use crate::{config, open_ram, Landing, ScriptedMedia, Seed};

const HEADER_FRAME: u64 = 25;
const CHUNK_FRAME: u64 = 65_577;

fn tight_segments() -> StoreConfig {
    config(1).with_blob_segment_bytes(HEADER_FRAME + 2 * CHUNK_FRAME + 50)
}

fn idx_files(disk: &RamDisk) -> Vec<String> {
    RamMedia::new(disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".idx"))
        .collect()
}

/// Two-writer power-loss test: Blob B is committed and acknowledged in sealed
/// segment 1. Writer W2 syncs active segment 2 up to L2; while W2's sync is
/// in flight, Writer W1 re-puts Blob B into segment 2 past L2 (unsynced!).
/// W2 finishes syncing L2 and runs `persist_durable_sealed`. Power fails
/// before W1's sync runs: reopening MUST still read acknowledged Blob B!
#[test]
fn early_sealed_index_never_drops_blob_superseded_in_unsynced_tail() {
    let disk = RamDisk::new();
    let cfg = config(1).with_blob_segment_bytes(128 << 10);
    let b_bytes = Seed::new(101).bytes(CHUNK);
    let filler_1 = Seed::new(102).bytes(CHUNK);
    let filler_2 = Seed::new(104).bytes(CHUNK);
    let d_bytes = Seed::new(103).bytes(4096);

    let w2_synced_l2 = Arc::new(Barrier::new(2));
    let w1_indexed = Arc::new(Barrier::new(2));
    let w2_finished = Arc::new(Barrier::new(2));
    let seg3_before_hits = Arc::new(AtomicU64::new(0));
    let seg3_after_hits = Arc::new(AtomicU64::new(0));

    let e_synced_l2 = Arc::clone(&w2_synced_l2);
    let e_w1_indexed = Arc::clone(&w1_indexed);
    let e_w2_done = Arc::clone(&w2_finished);
    let e_before = Arc::clone(&seg3_before_hits);
    let e_after = Arc::clone(&seg3_after_hits);

    // Use segment 3 as the active tail (its FusedMedia sync stripe differs from
    // the "blobs/segments" dir stripe used by `atomic_replace` on `0001.idx`).
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::Sync && name == "blobs/segments/0000000000000003.seg" {
            match at {
                Landing::Before => {
                    let hit = e_before.fetch_add(1, Ordering::SeqCst) + 1;
                    if hit == 3 {
                        // Wait until W2 finishes `persist_durable_sealed` so media
                        // stays unfused for W2, then simulate power cut before W1 syncs.
                        e_w2_done.wait();
                        return Err(Error::Crashed);
                    }
                }
                Landing::After => {
                    let hit = e_after.fetch_add(1, Ordering::SeqCst) + 1;
                    if hit == 2 {
                        // W2 durably synced seg 3 up to L2 (before W1 appends!).
                        // Hold W2 before `settle` + `persist_durable_sealed` while W1
                        // appends B's replacement into seg 3's unsynced tail.
                        e_synced_l2.wait();
                        e_w1_indexed.wait();
                    }
                }
            }
        }
        Ok(())
    });

    let (store, _) = Store::open(media, cfg.clone()).unwrap();
    let store = Arc::new(store);
    // Put B in segment 1, then put fillers to seal seg 1 & seg 2 and open seg 3.
    let blob_b = store.blobs().put(&b_bytes).unwrap();
    let blob_f1 = store.blobs().put(&filler_1).unwrap();
    let blob_f2 = store.blobs().put(&filler_2).unwrap();
    assert_eq!(segment_files(&disk).len(), 3, "segment 1 must be sealed");
    let dead_before = store.blobs().inventory().unwrap().dead_bytes;

    // W2 puts D into segment 3 (triggers seg3 sync hit #2).
    let w2_store = Arc::clone(&store);
    let w2_d = d_bytes.clone();
    let w2 = std::thread::spawn(move || w2_store.blobs().put(&w2_d).unwrap());

    // Wait until W2 has synced seg 3 up to L2 and is paused before `settle`.
    w2_synced_l2.wait();

    // W1 re-puts B into seg 3 past L2 (unsynced) and moves B off seg 1.
    let w1_store = Arc::clone(&store);
    let w1_b = b_bytes.clone();
    let w1 = std::thread::spawn(move || w1_store.blobs().put(&w1_b));

    // Wait until W1 has indexed B's replacement in seg 3 (superseded B in seg 1 becomes dead).
    while store.blobs().inventory().unwrap().dead_bytes == dead_before {
        std::thread::yield_now();
    }
    // Release W2 to settle L2 and run `persist_durable_sealed`.
    w1_indexed.wait();
    let blob_d = w2.join().unwrap();

    // Fail W1's sync (simulating power cut before W1's tail past L2 is synced).
    w2_finished.wait();
    assert!(
        w1.join().unwrap().is_err(),
        "W1 sync must fail on power cut"
    );
    drop(store);
    disk.crash();

    // Reopen: acknowledged Blob B MUST still be present and readable!
    let (reopened, _) = open_ram(&disk, cfg);
    assert_eq!(reopened.blobs().read_all(blob_b).unwrap(), b_bytes);
    assert_eq!(reopened.blobs().read_all(blob_f1).unwrap(), filler_1);
    assert_eq!(reopened.blobs().read_all(blob_f2).unwrap(), filler_2);
    assert_eq!(reopened.blobs().read_all(blob_d).unwrap(), d_bytes);
}

/// Two-writer test proving `persist_durable_sealed` genuinely executes and
/// refuses to write `.idx` for sealed segment 2 while segment 1 is unsynced.
#[test]
fn sealed_segment_index_waits_until_all_earlier_segments_are_durable() {
    let disk = RamDisk::new();
    let w1_bytes = Seed::new(81).bytes(2 * CHUNK);
    let w2_a = Seed::new(82).bytes(CHUNK);
    let w2_b = Seed::new(83).bytes(2 * CHUNK);

    let w1_paused = Arc::new(Barrier::new(2));
    let w2_done = Arc::new(Barrier::new(2));
    let seg1_syncs = Arc::new(AtomicU64::new(0));

    let e_paused = Arc::clone(&w1_paused);
    let e_done = Arc::clone(&w2_done);
    let e_seg1 = Arc::clone(&seg1_syncs);

    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::Sync
            && at == Landing::Before
            && name == "blobs/segments/0000000000000001.seg"
        {
            let hit = e_seg1.fetch_add(1, Ordering::SeqCst) + 1;
            if hit == 2 {
                // W1 appended chunk 2 to seg 1 and rolled its object frame to seg 2.
                // Hold W1 before syncing seg 1 so seg 1 stays unsynced while W2 runs.
                e_paused.wait();
                e_done.wait();
                return Err(Error::Crashed);
            }
        }
        Ok(())
    });

    let (store, _) = Store::open(media, tight_segments()).unwrap();
    let store = Arc::new(store);

    // W1 flushes chunk 1 (seg1 sync #1), then commits chunk 2 + object (rolls to seg 2).
    let w1_store = Arc::clone(&store);
    let w1_data = w1_bytes.clone();
    let w1 = std::thread::spawn(move || {
        let mut writer = w1_store.blobs().writer().unwrap();
        writer.push(&w1_data[..CHUNK]).unwrap();
        writer.flush().unwrap();
        writer.push(&w1_data[CHUNK..]).unwrap();
        writer.commit()
    });

    w1_paused.wait();
    assert_eq!(segment_files(&disk).len(), 2, "W1 rolled to segment 2");

    // W2 puts blobs into seg 2 and rolls past seg 2 into seg 3+, syncing seg 2 & seg 3
    // and genuinely executing `persist_durable_sealed` while seg 1 is STILL unsynced!
    let id_a = store.blobs().put(&w2_a).unwrap();
    let id_b = store.blobs().put(&w2_b).unwrap();
    assert!(
        segment_files(&disk).len() >= 3,
        "W2 sealed segment 2 and rolled to segment 3+"
    );
    assert!(
        idx_files(&disk).is_empty(),
        "persist_durable_sealed must not write any .idx while segment 1 is unsynced: {:?}",
        idx_files(&disk)
    );

    w2_done.wait();
    assert!(w1.join().unwrap().is_err(), "W1 sync failed on crash");
    drop(store);
    disk.crash();

    // After power loss, W2's synced blobs survive; W1's orphaned object in seg 2 is NOT indexed.
    let (reopened, _) = open_ram(&disk, tight_segments());
    assert_eq!(reopened.blobs().read_all(id_a).unwrap(), w2_a);
    assert_eq!(reopened.blobs().read_all(id_b).unwrap(), w2_b);
    assert_eq!(reopened.blobs().blob_ids().len(), 2);
    assert_eq!(reopened.blobs().staged_leases().len(), 1);
}

/// Stopping right after a segment roll before `sync_segments` completes must
/// not write a premature `.idx` missing the newly appended frames.
#[test]
fn crash_after_roll_before_sync_leaves_no_incomplete_segment_index() {
    let disk = RamDisk::new();
    let first = Seed::new(71).bytes(CHUNK);
    let second = Seed::new(72).bytes(2 * CHUNK);
    let kept = {
        let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
            MediaOp::Sync,
            is_segment,
            2,
            None,
        );
        let (store, _) = Store::open(media, tight_segments()).unwrap();
        let kept = store.blobs().put(&first).unwrap();
        assert!(store.blobs().put(&second).is_err(), "stopped before sync");
        kept
    };
    let segments = segment_files(&disk);
    assert!(
        segments.len() >= 2,
        "second put rolled past segment 1: {segments:?}"
    );
    assert!(
        idx_files(&disk).is_empty(),
        "unsynced rolled segment must not have a premature .idx: {:?}",
        idx_files(&disk)
    );
    disk.crash();
    let (store, _) = open_ram(&disk, tight_segments());
    assert_eq!(store.blobs().read_all(kept).unwrap(), first);
    assert_eq!(store.blobs().blob_ids().len(), 1);
}

/// Buffered segment scanning skips mid-segment bit rot and truncates a torn
/// trailing frame identically to single-frame scanning.
#[test]
fn buffered_segment_scanner_skips_bit_rot_and_truncates_torn_tail() {
    let disk = RamDisk::new();
    let a = Seed::new(91).bytes(CHUNK);
    let b = Seed::new(92).bytes(CHUNK);
    let c = Seed::new(93).bytes(CHUNK);
    let (id_a, id_b, id_c) = {
        let (store, _) = open_ram(&disk, config(1));
        let blobs = store.blobs();
        (
            blobs.put(&a).unwrap(),
            blobs.put(&b).unwrap(),
            blobs.put(&c).unwrap(),
        )
    };
    let [seg] = &segment_files(&disk)[..] else {
        panic!("expected single active segment");
    };
    let seg_bytes = disk.contents(seg).unwrap();
    let needle = &b[..64];
    let pos = seg_bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("blob B bytes present");
    assert!(disk.corrupt(seg, pos + 10, b"\xff"));
    RamMedia::new(&disk)
        .append(seg, &[0x40, 0x00, 0x00, 0x00, 1, 2, 3])
        .unwrap();

    let (store, _) = open_ram(&disk, config(1));
    let blobs = store.blobs();
    assert_eq!(blobs.read_all(id_a).unwrap(), a);
    assert!(blobs.read_all(id_b).is_err());
    assert_eq!(blobs.read_all(id_c).unwrap(), c);
    let d = Seed::new(94).bytes(1024);
    let id_d = blobs.put(&d).unwrap();
    assert_eq!(blobs.read_all(id_d).unwrap(), d);
}
