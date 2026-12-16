//! Where one frame ends and chunks begin, and the admission ceiling that
//! only commits obey.

use sha2::{Digest, Sha256};
use worth_store::{
    Durability, Error, RamDisk, Store, DEFAULT_MAX_COMMIT_BYTES, MAX_PROTOCOL_COMMIT_BYTES,
};

use super::{frames, kinds, payload, Frame, FRAME_LIMIT, MIB, SLICE, WAL};
use crate::{config, open_ram};

/// Up to the frame ceiling a record is the unchanged single frame: its
/// length, then the payload right behind the header. One byte more cuts it
/// into four full slices and a one-byte `End`, all under one LSN and epoch.
#[test]
fn the_frame_ceiling_is_one_frame_and_one_byte_more_is_five_chunks() {
    for (len, expected) in [
        (FRAME_LIMIT - 1, vec![1]),
        (FRAME_LIMIT, vec![1]),
        (FRAME_LIMIT + 1, vec![3, 4, 4, 4, 5]),
    ] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let record = payload(len, 7);
        let durable = store
            .commit(&record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        assert_eq!(durable.lsn().get(), 1);
        let raw = disk.contents(WAL).unwrap();
        let found = frames(&raw);
        assert_eq!(kinds(&raw), expected, "{len}");
        assert!(found
            .iter()
            .all(|f| (f.lsn, f.epoch) == (1, found[0].epoch)));
        assert_eq!(found.last().unwrap().end(), raw.len());
        if expected == [1] {
            assert_eq!(found[0].len, len);
            assert_eq!(&raw[40 + 24..], record.as_slice());
            continue;
        }
        let [begin, cont, .., end]: [Frame; 5] = found.try_into().unwrap();
        assert_eq!(
            (begin.len, cont.len, end.len),
            (16 + SLICE, 4 + SLICE, 36 + 1)
        );
        let prefix = &raw[begin.start + 24..begin.start + 40];
        assert_eq!(prefix[..8], (len as u64).to_le_bytes());
        assert_eq!(prefix[8..12], 5_u32.to_le_bytes());
        assert_eq!(prefix[12..16], 0_u32.to_le_bytes());
        let tail = &raw[end.start + 24..end.end()];
        assert_eq!(tail[..4], 4_u32.to_le_bytes());
        assert_eq!(tail[4..36], Sha256::digest(&record)[..]);
        assert_eq!(tail[36..], record[4 * SLICE..]);
        drop(store);
        let (_, recovery) = open_ram(&disk, config(1));
        assert_eq!(recovery.records().len(), 1);
        assert_eq!(recovery.records()[0].payload(), record.as_slice());
        assert_eq!(recovery.report().truncated_bytes, 0);
    }
}

/// A borrowed record is copied once only past the frame ceiling; owned or
/// borrowed, the same record writes the same bytes.
#[test]
fn owned_and_borrowed_commits_write_identical_logs() {
    let record = payload(20 * MIB + 3, 1);
    let mut logs = Vec::new();
    for owned in [false, true] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let _ = store
            .commit(b"seed", Durability::StrictFullSync, ())
            .unwrap();
        let commit = if owned {
            store.commit_owned(record.clone(), Durability::StrictFullSync, ())
        } else {
            store.commit(&record, Durability::StrictFullSync, ())
        };
        assert_eq!(commit.unwrap().durable().unwrap().lsn().get(), 2);
        logs.push(disk.contents(WAL).unwrap());
    }
    assert_eq!(logs[0], logs[1]);
}

/// The ceiling admits exactly its own size. One byte more is refused before
/// any LSN or media write, and the store keeps committing.
#[test]
fn the_admission_ceiling_is_inclusive_and_one_byte_more_writes_nothing() {
    let cap = 20 * MIB;
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_max_commit_bytes(cap as u64));
    assert_eq!(store.max_commit_bytes(), cap as u64);
    let lsn = store
        .commit_owned(payload(cap, 2), Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap()
        .lsn();
    let before = store.media_counters();
    for owned in [false, true] {
        let over = payload(cap + 1, 3);
        let refused = if owned {
            store.commit_owned(over, Durability::StrictFullSync, ())
        } else {
            store.commit(&over, Durability::StrictFullSync, ())
        };
        assert!(
            matches!(refused, Err(Error::TooLarge { bytes, limit }) if bytes == cap as u64 + 1 && limit == cap as u64),
            "{:?}",
            refused.err()
        );
    }
    let spent = store.media_counters().since(&before);
    assert_eq!((spent.writes, spent.write_bytes, spent.syncs()), (0, 0, 0));
    assert_eq!(store.last_lsn(), lsn);
    let next = store
        .commit(b"after", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(next.lsn().get(), lsn.get() + 1);
    assert!(Store::validate_record_within(&payload(cap, 0), cap as u64).is_ok());
    assert!(matches!(
        Store::validate_record_within(&payload(cap + 1, 0), cap as u64),
        Err(Error::TooLarge { .. })
    ));
}

#[test]
fn the_admission_ceiling_is_configured_within_the_protocol_range() {
    assert_eq!(config(1).max_commit_bytes(), DEFAULT_MAX_COMMIT_BYTES);
    assert_eq!(DEFAULT_MAX_COMMIT_BYTES, 256 << 20);
    assert_eq!(MAX_PROTOCOL_COMMIT_BYTES, 1 << 30);
    for (bytes, valid) in [
        (FRAME_LIMIT as u64 - 1, false),
        (FRAME_LIMIT as u64, true),
        (MAX_PROTOCOL_COMMIT_BYTES, true),
        (MAX_PROTOCOL_COMMIT_BYTES + 1, false),
    ] {
        let opened = Store::open(
            worth_store::RamMedia::new(&RamDisk::new()),
            config(1).with_max_commit_bytes(bytes),
        );
        assert_eq!(opened.is_ok(), valid, "{bytes}");
        if !valid {
            assert!(matches!(opened, Err(Error::InvalidConfig { .. })));
        }
    }
}

/// Lowering a node's admission ceiling never wedges what it already holds:
/// reopen, durable reads and the archive cursor take the larger record,
/// and only new commits meet the lower ceiling.
#[test]
fn a_lowered_admission_ceiling_still_reopens_and_reads_larger_records() {
    let disk = RamDisk::new();
    let wide = payload(32 * MIB, 4);
    let (store, _) = open_ram(&disk, config(1).with_max_commit_bytes(64 << 20));
    let _ = store
        .commit(b"seed", Durability::StrictFullSync, ())
        .unwrap();
    let _ = store
        .commit_owned(wide.clone(), Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let lower = config(1).with_max_commit_bytes(FRAME_LIMIT as u64);
    let (store, recovery) = open_ram(&disk, lower);
    let records = recovery.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].payload(), wide.as_slice());
    let read = store.covered_range(u64::MAX).unwrap().read(1, 2).unwrap();
    assert_eq!(read.records().unwrap()[0].payload(), wide.as_slice());
    assert!(matches!(
        store.commit(&wide, Durability::StrictFullSync, ()),
        Err(Error::TooLarge { limit, .. }) if limit == FRAME_LIMIT as u64
    ));
}
