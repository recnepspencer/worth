//! Damage to a chunked record is cut only from an unacknowledged tail; in
//! acknowledged history, a sealed segment, a frame of the wrong role or an
//! unreserved epoch hidden behind a valid `Begin`, recovery refuses and
//! changes nothing.

use worth_store::{Durability, Error, RamDisk, RamMedia, Store};

use super::{
    append_durably, broken_sequences, frames, landed_unsynced, payload, reseal, sealed_frame,
    seeded, MIB, WAL,
};
use crate::suite::acknowledged_wal::{image, refuses_unchanged};
use crate::{config, open_ram};

const SEED_END: usize = 40 + 24 + 4;

/// A seeded log followed by a whole 17 MiB record: acknowledged, or landed
/// but never synced because the process exited first.
fn with_chunked_tail(acknowledged: bool) -> (RamDisk, Vec<u8>) {
    let record = payload(17 * MIB, 3);
    if !acknowledged {
        return (landed_unsynced(&record), record);
    }
    let disk = seeded();
    let (store, _) = open_ram(&disk, config(1));
    let _ = store
        .commit(&record, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    (disk, record)
}

/// Byte offsets inside `Begin`'s slice, `Cont[2]`'s slice, `End`'s SHA-256
/// and `End`'s slice.
fn targets(disk: &RamDisk) -> [usize; 4] {
    let raw = disk.contents(WAL).unwrap();
    let f = frames(&raw);
    assert_eq!(
        f.iter().map(|f| f.kind).collect::<Vec<_>>(),
        [1, 3, 4, 4, 4, 5]
    );
    [
        f[1].start + 24 + 16 + 100,
        f[3].start + 24 + 4 + 100,
        f[5].start + 24 + 4 + 5,
        f[5].start + 24 + 36 + 10,
    ]
}

fn flip(disk: &RamDisk, name: &str, at: usize) {
    let byte = disk.contents(name).unwrap()[at] ^ 0x20;
    assert!(disk.corrupt(name, at, &[byte]));
}

#[test]
fn damage_anywhere_in_an_unacknowledged_chunked_tail_cuts_the_whole_record() {
    for target in 0..4 {
        let (disk, _) = with_chunked_tail(false);
        let at = targets(&disk)[target];
        let len = disk.contents(WAL).unwrap().len();
        flip(&disk, WAL, at);
        let (_, recovery) = open_ram(&disk, config(1));
        assert_eq!(recovery.records().len(), 1, "{target}");
        assert_eq!(
            recovery.report().truncated_bytes,
            (len - SEED_END) as u64,
            "{target}"
        );
        assert_eq!(disk.contents(WAL).unwrap().len(), SEED_END);
    }
}

/// A valid-CRC `End` whose SHA-256 disagrees with the slices is as torn as
/// a failed CRC.
#[test]
fn a_resealed_end_with_the_wrong_digest_is_never_reassembled() {
    let (disk, _) = with_chunked_tail(false);
    let raw = disk.contents(WAL).unwrap();
    let end = *frames(&raw).last().unwrap();
    let mut frame = raw[end.start..end.end()].to_vec();
    frame[24 + 4] ^= 1;
    let forged = reseal(&frame, end.epoch, end.kind);
    assert!(disk.corrupt(WAL, end.start, &forged));
    let (_, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(disk.contents(WAL).unwrap().len(), SEED_END);
}

#[test]
fn damage_anywhere_in_an_acknowledged_chunked_record_refuses_recovery() {
    for target in 0..4 {
        let (disk, _) = with_chunked_tail(true);
        let at = targets(&disk)[target];
        flip(&disk, WAL, at);
        refuses_unchanged(&disk);
    }
}

#[test]
fn damage_to_a_chunked_record_in_a_sealed_segment_refuses_recovery() {
    let small = config(1).with_segment_bytes(4096);
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, small.clone());
    for record in [b"seed".to_vec(), payload(17 * MIB, 1), b"after".to_vec()] {
        let _ = store
            .commit(&record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    drop(store);
    let segments: Vec<String> = worth_store::Media::list(&RamMedia::new(&disk), "wal").unwrap();
    assert_eq!(segments.len(), 3, "{segments:?}");
    let sealed = format!("wal/{}", segments[1]);
    let raw = disk.contents(&sealed).unwrap();
    let kinds: Vec<u8> = frames(&raw).iter().map(|f| f.kind).collect();
    assert_eq!(kinds, [3, 4, 4, 4, 5], "a chunked LSN owns its segment");
    flip(&disk, &sealed, frames(&raw)[2].start + 40);
    let before = image(&disk, "");
    let refused = Store::open(RamMedia::new(&disk), small);
    assert!(
        matches!(refused, Err(Error::Corrupt { .. })),
        "{:?}",
        refused.err()
    );
    assert_eq!(image(&disk, ""), before);
}

/// A checksummed frame of the voter role (or of no role) in a standalone
/// log is corruption, never a torn tail to cut.
#[test]
fn a_valid_frame_of_another_role_refuses_recovery() {
    for kind in [0, 2, 6, 7, 8, 9] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let _ = store
            .commit(b"seed", Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        drop(store);
        let epoch = frames(&disk.contents(WAL).unwrap())[0].epoch;
        append_durably(&disk, WAL, &sealed_frame(2, epoch, kind, &[0; 40]));
        let before = image(&disk, "");
        let refused = Store::open(RamMedia::new(&disk), config(1));
        assert!(
            matches!(
                refused,
                Err(Error::Corrupt {
                    reason: "frame kind disagrees with store role",
                    ..
                })
            ),
            "{kind}: {:?}",
            refused.err()
        );
        assert_eq!(image(&disk, ""), before);
    }
}

/// A `Cont` stamped with an epoch the manifest never reserved, behind a
/// `Begin` of the current epoch, is a writer this store never admitted.
#[test]
fn an_unreserved_epoch_behind_a_valid_begin_refuses_recovery() {
    for chunk in [2, 5] {
        let (disk, _) = with_chunked_tail(false);
        let raw = disk.contents(WAL).unwrap();
        let frame = frames(&raw)[chunk];
        let forged = reseal(&raw[frame.start..frame.end()], frame.epoch + 1, frame.kind);
        assert!(disk.corrupt(WAL, frame.start, &forged));
        refuses_unchanged(&disk);
    }
}

/// The role law covers the whole checksummed tail: a valid frame of another
/// role hidden behind a chunk sequence the reassembly rejects is still
/// corruption, never a torn tail cut along with the broken sequence.
#[test]
fn a_frame_of_another_role_behind_a_broken_chunk_sequence_refuses_recovery() {
    for case in 0..3 {
        for kind in [2, 6, 7, 8, 9] {
            let disk = seeded();
            let epoch = frames(&disk.contents(WAL).unwrap())[0].epoch;
            append_durably(&disk, WAL, &broken_sequences(2, epoch, 3)[case]);
            append_durably(&disk, WAL, &sealed_frame(3, epoch, kind, &[0; 40]));
            let before = image(&disk, "");
            let refused = Store::open(RamMedia::new(&disk), config(1));
            assert!(
                matches!(
                    refused,
                    Err(Error::Corrupt {
                        reason: "frame kind disagrees with store role",
                        ..
                    })
                ),
                "case {case}, kind {kind}: {:?}",
                refused.err()
            );
            assert_eq!(image(&disk, ""), before, "case {case}, kind {kind}");
        }
    }
}

/// The same broken sequences with nothing foreign behind them are an
/// unacknowledged torn tail: recovery cuts them and keeps the seed.
#[test]
fn a_broken_chunk_sequence_alone_is_a_torn_tail() {
    for case in 0..3 {
        let disk = seeded();
        let epoch = frames(&disk.contents(WAL).unwrap())[0].epoch;
        append_durably(&disk, WAL, &broken_sequences(2, epoch, 3)[case]);
        let (_, recovery) = open_ram(&disk, config(1));
        assert_eq!(recovery.records().len(), 1, "case {case}");
        assert_eq!(disk.contents(WAL).unwrap().len(), SEED_END, "case {case}");
    }
}
