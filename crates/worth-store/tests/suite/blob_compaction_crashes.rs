//! Crashes at every durable step of a compacting collection pass, on media
//! that models power loss and on a real file system: the kept blob always
//! reads back bit-exact, and a later pass finishes reclaiming the disk.

use worth_store::{FsMedia, Media, MediaOp, RamDisk, RamMedia, Store};

use crate::suite::blob_disk::{is_segment, is_segment_index};
use crate::suite::blob_segment_compaction::{
    assert_intact, collect_until_settled, small_segments, upload_pair, Pair, CHUNK,
};
use crate::{open_ram, scratch_dir, ScriptedMedia};

type Matcher = fn(&str) -> bool;

/// Every durable step of the first compacting pass: the copy (torn), its
/// sync, the index files, and the unlinks.
const STEPS: [(MediaOp, Matcher, u64, Option<usize>); 6] = [
    (MediaOp::Append, is_segment, 1, Some(CHUNK / 2)),
    (MediaOp::Sync, is_segment, 1, None),
    (MediaOp::AtomicReplace, is_segment_index, 1, None),
    (MediaOp::AtomicReplace, is_segment_index, 2, None),
    (MediaOp::Remove, is_segment, 1, None),
    (MediaOp::Remove, is_segment_index, 1, None),
];

/// Runs the first collection pass on `media`, which stops at a step.
fn crashing_pass(media: impl Media + 'static, pair: &Pair) {
    let (store, _) = Store::open(media, small_segments(25)).unwrap();
    let pass = store
        .blobs()
        .reclaim_within_budget(&[pair.live.0], worth_store::ReclaimLimits::UNBOUNDED);
    assert!(pass.is_err(), "the media stopped mid-pass");
}

/// After the crash: the kept blob is intact, and collecting to the end
/// leaves exactly its chunks.
fn recovered(store: &Store, pair: &Pair) {
    assert_intact(store.blobs(), &pair.live);
    collect_until_settled(store.blobs(), pair.live.0);
    let inventory = store.blobs().inventory().unwrap();
    assert_eq!((inventory.blobs, inventory.chunks), (1, 6), "{inventory:?}");
    assert!(
        inventory.segment_bytes < 9 * CHUNK as u64,
        "the disk was reclaimed: {inventory:?}"
    );
    assert_intact(store.blobs(), &pair.live);
}

#[test]
fn a_power_loss_at_any_compaction_step_keeps_the_live_blob() {
    for (op, matches, nth, torn) in STEPS {
        for power_loss in [true, false] {
            let disk = RamDisk::new();
            let pair = upload_pair(&open_ram(&disk, small_segments(25)).0, true);
            let media =
                ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(op, matches, nth, torn);
            crashing_pass(media, &pair);
            if power_loss {
                disk.crash();
            }
            let (store, _) = open_ram(&disk, small_segments(25));
            recovered(&store, &pair);
        }
    }
}

#[test]
fn a_process_crash_at_any_compaction_step_on_a_file_system_keeps_the_live_blob() {
    for (step, (op, matches, nth, torn)) in STEPS.into_iter().enumerate() {
        let dir = scratch_dir(&format!("blob-compaction-crash-{step}"));
        let pair = {
            let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), small_segments(25)).unwrap();
            upload_pair(&store, true)
        };
        let media = ScriptedMedia::new(FsMedia::open(&dir).unwrap())
            .stopping_at_named(op, matches, nth, torn);
        crashing_pass(media, &pair);
        let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), small_segments(25)).unwrap();
        recovered(&store, &pair);
    }
}

/// A torn segment append on a real file system: the process dies with half
/// a frame on disk, and reopening cuts it off before appending again.
#[test]
fn a_torn_segment_append_on_a_file_system_is_cut_off() {
    let dir = scratch_dir("blob-torn-append");
    let bytes = crate::Seed::new(9).bytes(5 * CHUNK + 9);
    {
        let media = ScriptedMedia::new(FsMedia::open(&dir).unwrap()).stopping_at_named(
            MediaOp::Append,
            is_segment,
            3,
            Some(CHUNK / 3),
        );
        let (store, _) = Store::open(media, small_segments(25)).unwrap();
        let mut writer = store.blobs().writer().unwrap();
        assert!(writer.push(&bytes).is_err());
    }
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), small_segments(25)).unwrap();
    let blobs = store.blobs();
    let [lease] = blobs.staged_leases()[..] else {
        panic!("one staged lease");
    };
    let mut writer = blobs.resume(lease).unwrap();
    assert_eq!(writer.durable_len(), 2 * CHUNK as u64);
    writer.push(&bytes[2 * CHUNK..]).unwrap();
    let blob = writer.commit().unwrap();
    drop(store);
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), small_segments(25)).unwrap();
    assert_intact(store.blobs(), &(blob, bytes));
}
