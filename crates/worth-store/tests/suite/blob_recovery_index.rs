//! Recovering the blob index from segment index files and tail scans never
//! indexes an object whose chunks a power loss took, and never brings back
//! what collection removed: not through the stale index file of a segment
//! whose entries a later segment superseded, nor through an index file
//! that covered torn bytes a later power loss took back.

use std::collections::BTreeSet;

use worth_store::{
    BlobId, BlobStore, Media, MediaOp, RamDisk, RamMedia, ReclaimLimits, Store, StoreConfig,
    SyncStrength,
};

use crate::suite::blob_disk::{is_segment, is_segment_index, segment_files};
use crate::suite::blob_segment_compaction::{small_segments, upload_pair, CHUNK};
use crate::{config, open_ram, ScriptedMedia, Seed};

const HEADER_FRAME: u64 = 25;
const CHUNK_FRAME: u64 = 65_577;

/// 128 KiB segments: a header and one chunk frame, then small frames only.
/// Never compacted, so collection leaves frames where they are.
fn uncompacted() -> StoreConfig {
    config(1)
        .with_blob_segment_bytes(128 << 10)
        .with_blob_compaction_dead_percent(100)
}

/// Every listed blob reads back whole, and they are exactly `kept`.
fn assert_exactly(blobs: &BlobStore, kept: &[(BlobId, &[u8])]) {
    let listed: BTreeSet<BlobId> = blobs.blob_ids().into_iter().collect();
    let expected: BTreeSet<BlobId> = kept.iter().map(|(blob, _)| *blob).collect();
    assert_eq!(listed, expected, "collected blobs stay collected");
    for (blob, bytes) in kept {
        assert_eq!(&blobs.read_all(*blob).unwrap(), bytes);
    }
}

/// A commit's last chunk lands in one segment and its object frame rolls
/// to the next. Power fails before the older segment syncs, after another
/// writer's sync of the newer one: the object frame survives its chunk.
/// It is not indexed, its lease is not taken for committed, and the
/// upload resumes from its last flush.
#[test]
fn an_object_frame_whose_chunks_a_power_loss_took_is_not_indexed() {
    // A header and two chunk frames, with 50 bytes to spare: too few for
    // an object frame.
    let tight = || config(1).with_blob_segment_bytes(HEADER_FRAME + 2 * CHUNK_FRAME + 50);
    let disk = RamDisk::new();
    let bytes = Seed::new(31).bytes(2 * CHUNK);
    {
        let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
            MediaOp::Sync,
            is_segment,
            2,
            None,
        );
        let (store, _) = Store::open(media, tight()).unwrap();
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes[..CHUNK]).unwrap();
        writer.flush().unwrap();
        writer.push(&bytes[CHUNK..]).unwrap();
        assert!(writer.commit().is_err(), "the media stopped");
    }
    let segments = segment_files(&disk);
    assert_eq!(
        segments.len(),
        2,
        "the object frame rolled to a fresh segment"
    );
    // Another writer appending to the newer segment syncs it.
    RamMedia::new(&disk)
        .sync(&segments[1], SyncStrength::Full)
        .unwrap();
    disk.crash();
    let (store, _) = open_ram(&disk, tight());
    let blobs = store.blobs();
    assert!(blobs.blob_ids().is_empty(), "the object lost its chunk");
    let [lease] = blobs.staged_leases()[..] else {
        panic!("the upload is still staged: {:?}", blobs.staged_leases());
    };
    let mut writer = blobs.resume(lease).unwrap();
    assert_eq!(writer.durable_len(), CHUNK as u64);
    writer.push(&bytes[CHUNK..]).unwrap();
    let blob = writer.commit().unwrap();
    assert_exactly(blobs, &[(blob, &bytes)]);
}

/// A blob put again writes only a fresh object frame, here in a later
/// segment each time. After a reopen that finds the newest by a tail scan,
/// collection drops it; the older segment whose index file still named
/// the blob is rewritten too, so the blob stays collected.
#[test]
fn a_blob_put_again_in_a_later_segment_stays_collected_after_reopen() {
    let disk = RamDisk::new();
    let small = Seed::new(41).bytes(1000);
    let content: Vec<Vec<u8>> = (42..45).map(|seed| Seed::new(seed).bytes(CHUNK)).collect();
    let mut kept = Vec::new();
    {
        let (store, _) = open_ram(&disk, uncompacted());
        let blobs = store.blobs();
        blobs.put(&small).unwrap();
        kept.push(blobs.put(&content[0]).unwrap());
        kept.push(blobs.put(&content[1]).unwrap());
        blobs.put(&small).unwrap();
        store.checkpoint(&[], store.last_lsn()).unwrap();
        kept.push(blobs.put(&content[2]).unwrap());
        blobs.put(&small).unwrap();
        assert_eq!(segment_files(&disk).len(), 3, "one segment per large blob");
    }
    {
        let (store, _) = open_ram(&disk, uncompacted());
        let blobs = store.blobs();
        blobs
            .reclaim_within_budget(&kept, ReclaimLimits::UNBOUNDED)
            .unwrap();
    }
    disk.crash();
    let (store, _) = open_ram(&disk, uncompacted());
    let kept: Vec<_> = kept
        .into_iter()
        .zip(content.iter().map(Vec::as_slice))
        .collect();
    assert_exactly(store.blobs(), &kept);
}

/// A pass that never compacts collects one blob of a pair. Power fails at
/// the next, compacting pass's first index file, after its copies synced:
/// on reopen the copies supersede the compacted segment's entries, and
/// nothing else touches that segment. A last pass collects everything and
/// power fails before it unlinks a segment: the compacted segment's index
/// file was rewritten as well, so nothing returns.
#[test]
fn entries_a_compaction_copied_stay_collected_after_a_later_crash() {
    let disk = RamDisk::new();
    let pair = upload_pair(&open_ram(&disk, small_segments(25)).0, true);
    open_ram(&disk, small_segments(100))
        .0
        .blobs()
        .reclaim_within_budget(&[pair.live.0], ReclaimLimits::UNBOUNDED)
        .unwrap();
    let stops: [(MediaOp, fn(&str) -> bool, &[BlobId]); 2] = [
        (MediaOp::AtomicReplace, is_segment_index, &[pair.live.0]),
        (MediaOp::Remove, is_segment, &[]),
    ];
    for (op, matches, live) in stops {
        let media =
            ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(op, matches, 1, None);
        let (store, _) = Store::open(media, small_segments(25)).unwrap();
        let pass = store
            .blobs()
            .reclaim_within_budget(live, ReclaimLimits::UNBOUNDED);
        assert!(pass.is_err(), "the media stopped mid-pass");
        drop(store);
        disk.crash();
    }
    let (store, _) = open_ram(&disk, small_segments(25));
    assert!(store.blobs().blob_ids().is_empty());
    assert!(store.blobs().chunk_digests().is_empty());
}

/// Torn bytes that never synced lie past a sealed segment's last frame,
/// as a power loss's partial writeback can leave them. Reopening syncs
/// them before a later index file covers them, so a collection pass that
/// rewrites that index file survives the next power loss.
#[test]
fn torn_bytes_past_a_sealed_segment_never_resurrect_collected_blobs() {
    let disk = RamDisk::new();
    let small = Seed::new(51).bytes(1000);
    let other = Seed::new(53).bytes(CHUNK);
    let (kept, dead) = {
        let (store, _) = open_ram(&disk, uncompacted());
        let blobs = store.blobs();
        let small_blob = blobs.put(&small).unwrap();
        let dead = blobs.put(&Seed::new(52).bytes(CHUNK)).unwrap();
        let other_blob = blobs.put(&other).unwrap();
        store.checkpoint(&[], store.last_lsn()).unwrap();
        ([small_blob, other_blob], dead)
    };
    let segments = segment_files(&disk);
    assert_eq!(
        segments.len(),
        2,
        "the dead blob lies in the sealed segment"
    );
    RamMedia::new(&disk)
        .append(&segments[0], &[0xA5; 100])
        .unwrap();
    {
        let (store, _) = open_ram(&disk, uncompacted());
        let report = store
            .blobs()
            .reclaim_within_budget(&kept, ReclaimLimits::UNBOUNDED)
            .unwrap();
        assert_eq!(report.objects_removed, 1);
    }
    disk.crash();
    let (store, _) = open_ram(&disk, uncompacted());
    assert!(!store.blobs().blob_ids().contains(&dead));
    assert_exactly(store.blobs(), &[(kept[0], &small), (kept[1], &other)]);
}

/// Stop a roll with a fully synced header visible under its new name, but
/// without a directory flush. Process exit preserves this volatile mapping.
/// A later put reuses the header, so its own file sync cannot save the name.
#[test]
fn a_renamed_segment_adopted_after_process_exit_survives_power_loss() {
    use std::fs;
    use std::io::Write;
    use worth_store::FsMedia;

    const CHILD: &str = "WORTH_SEGMENT_RENAME";
    if let Some(root) = std::env::var_os(CHILD) {
        let media = ScriptedMedia::new(FsMedia::open(&root).unwrap()).with_payload_hook(Box::new(
            move |op, name, at, header| {
                if op == MediaOp::AtomicReplace && is_segment(name) && at == crate::Landing::Before
                {
                    let path = std::path::Path::new(&root).join(name);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    let staged = path.with_extension("tmp");
                    let mut file = fs::File::create_new(&staged).unwrap();
                    file.write_all(header).unwrap();
                    file.sync_all().unwrap();
                    drop(file);
                    fs::rename(staged, path).unwrap();
                    std::process::exit(43);
                }
                Ok(())
            },
        ));
        let (store, _) = Store::open(media, config(1)).unwrap();
        store.blobs().put(b"interrupted").unwrap();
        panic!("roll did not reach rename");
    }

    let dir = crate::scratch_dir("blob-rename");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact","suite::blob_recovery_index::a_renamed_segment_adopted_after_process_exit_survives_power_loss"])
        .env(CHILD,&dir).status().unwrap();
    assert_eq!(status.code(), Some(43));

    // Carry the child's actual bytes onto the power-loss simulator.
    // Only the newly renamed file lacks a durable directory entry.
    let disk = RamDisk::new();
    let device = RamMedia::new(&disk);
    let media = FsMedia::open(&dir).unwrap();
    for folder in ["wal", "blobs/segments"] {
        for file in media.list(folder).unwrap() {
            let name = format!("{folder}/{file}");
            let bytes = fs::read(dir.join(&name)).unwrap();
            device.write_at(&name, 0, &bytes).unwrap();
            device.sync(&name, SyncStrength::Full).unwrap();
        }
    }
    device.sync_namespace("wal").unwrap();
    device
        .atomic_replace("manifest", &fs::read(dir.join("manifest")).unwrap())
        .unwrap();
    drop(media);
    fs::remove_dir_all(dir).unwrap();
    let names = segment_files(&disk);
    assert_eq!(names.len(), 1);
    let (store, _) = open_ram(&disk, config(1));
    let blob = store.blobs().put(b"accepted").unwrap();
    assert_eq!(segment_files(&disk), names);
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, config(1));
    assert_exactly(store.blobs(), &[(blob, b"accepted")]);
}

/// Stopping right after a segment roll before `sync_segments` completes must
/// not write a premature `.idx` missing the newly appended frames.
#[test]
fn crash_after_roll_before_sync_leaves_no_incomplete_segment_index() {
    let tight = || config(1).with_blob_segment_bytes(HEADER_FRAME + 2 * CHUNK_FRAME + 50);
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
        let (store, _) = Store::open(media, tight()).unwrap();
        let kept = store.blobs().put(&first).unwrap();
        assert!(store.blobs().put(&second).is_err(), "stopped before sync");
        kept
    };
    let segments = segment_files(&disk);
    assert!(
        segments.len() >= 2,
        "second put rolled past segment 1: {segments:?}"
    );
    let idx_files: Vec<String> = RamMedia::new(&disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".idx"))
        .collect();
    assert!(
        idx_files.is_empty(),
        "unsynced rolled segment must not have a premature .idx: {idx_files:?}"
    );
    disk.crash();
    let (store, _) = open_ram(&disk, tight());
    assert_exactly(store.blobs(), &[(kept, &first)]);
}

/// When segment 1 has unsynced chunks and segment 2 rolls and syncs via
/// another writer, segment 2's `.idx` must NOT be persisted while segment 1
/// remains unsynced, so an object in segment 2 cannot falsely vouch for lost
/// chunks after power loss.
#[test]
fn sealed_segment_index_waits_until_all_earlier_segments_are_durable() {
    let tight = || config(1).with_blob_segment_bytes(HEADER_FRAME + 2 * CHUNK_FRAME + 50);
    let disk = RamDisk::new();
    let bytes = Seed::new(81).bytes(2 * CHUNK);
    {
        let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
            MediaOp::Sync,
            is_segment,
            2,
            None,
        );
        let (store, _) = Store::open(media, tight()).unwrap();
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes[..CHUNK]).unwrap();
        writer.flush().unwrap();
        writer.push(&bytes[CHUNK..]).unwrap();
        assert!(writer.commit().is_err());
    }
    let idx_files: Vec<String> = RamMedia::new(&disk)
        .list("blobs/segments")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with(".idx"))
        .collect();
    assert!(
        idx_files.is_empty(),
        "no .idx may be persisted while segment 1 is unsynced: {idx_files:?}"
    );
    disk.crash();
    let (store, _) = open_ram(&disk, tight());
    assert!(store.blobs().blob_ids().is_empty());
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
    // Corrupt one byte inside blob B's chunk frame and append a torn frame tail.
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
    // Subsequent put appends cleanly after the truncated torn tail.
    let d = Seed::new(94).bytes(1024);
    let id_d = blobs.put(&d).unwrap();
    assert_eq!(blobs.read_all(id_d).unwrap(), d);
}
