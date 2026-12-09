//! CRC32C and the WAL frames it guards.

use proptest::prelude::*;
use worth_store::{crc32c, Durability, Error, RamDisk};

use crate::{config, open_ram};

/// The bitwise definition (reflected Castagnoli polynomial).
fn reference(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0x82f6_3b78
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn crc32c_matches_the_standard_check_values() {
    assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    assert_eq!(crc32c(b""), 0);
    assert_eq!(crc32c(&[0; 32]), 0x8a91_36aa);
    assert_eq!(crc32c(&[0xff; 32]), 0x62a8_ab43);
}

proptest! {
    #[test]
    fn slicing_by_eight_matches_the_bitwise_definition(bytes in proptest::collection::vec(any::<u8>(), 0..300), skip in 0_usize..8) {
        let slice = &bytes[skip.min(bytes.len())..];
        prop_assert_eq!(crc32c(slice), reference(slice));
    }
}

/// Flipping any bit of the last frame loses exactly that record: recovery
/// never returns altered bytes and never refuses the store.
#[test]
fn every_single_bit_flip_in_the_last_frame_drops_only_that_record() {
    let payload = b"guarded!";
    let segment = "wal/0000000000000001.wal";
    let frame_start = {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let _ = store
            .commit(b"first", Durability::StrictFullSync, ())
            .unwrap();
        disk.contents(segment).unwrap().len()
    };
    for bit in 0..(24 + payload.len()) * 8 {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let _ = store
            .commit(b"first", Durability::StrictFullSync, ())
            .unwrap();
        let _ = store
            .commit(payload, Durability::StrictFullSync, ())
            .unwrap();
        drop(store);
        let at = frame_start + bit / 8;
        let byte = disk.contents(segment).unwrap()[at] ^ (1 << (bit % 8));
        assert!(disk.corrupt(segment, at, &[byte]));
        let (_, recovery) = open_ram(&disk, config(1));
        let payloads: Vec<&[u8]> = recovery
            .records()
            .iter()
            .map(|record| record.payload())
            .collect();
        assert_eq!(payloads, [b"first".as_slice()], "bit {bit}");
    }
}

#[test]
fn a_damaged_frame_inside_a_sealed_segment_is_refused_not_skipped() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_segment_bytes(4096));
    for n in 0..20_u8 {
        let _ = store
            .commit(&[n; 400], Durability::StrictFullSync, ())
            .unwrap();
    }
    drop(store);
    let sealed = "wal/0000000000000001.wal";
    assert!(disk.corrupt(sealed, 40 + 24 + 7, b"\xff"));
    let refused = worth_store::Store::open(
        worth_store::RamMedia::new(&disk),
        config(1).with_segment_bytes(4096),
    );
    assert!(
        matches!(refused, Err(Error::Corrupt { .. })),
        "{:?}",
        refused.err()
    );
}

/// A segment header whose checksum is valid but whose first LSN is 0 (no
/// LSN is 0) is corruption, not a log that starts before its first record.
#[test]
fn a_checksummed_segment_header_naming_lsn_zero_is_refused_as_corrupt() {
    let disk = RamDisk::new();
    drop(open_ram(&disk, config(1)));
    let segment = "wal/0000000000000001.wal";
    let mut header = disk.contents(segment).unwrap()[..32].to_vec();
    assert_eq!(
        header[24..32],
        1_u64.to_le_bytes(),
        "the first segment starts at LSN 1"
    );
    header[24..32].copy_from_slice(&0_u64.to_le_bytes());
    let crc = crc32c(&header);
    assert!(disk.corrupt(segment, 24, &0_u64.to_le_bytes()));
    assert!(disk.corrupt(segment, 32, &crc.to_le_bytes()));
    let refused = worth_store::Store::open(worth_store::RamMedia::new(&disk), config(1));
    assert!(
        matches!(refused, Err(Error::Corrupt { offset: 24, .. })),
        "{:?}",
        refused.err()
    );
}

/// A damaged header in front of durable frames is corruption, not a
/// segment torn while it was created: opening refuses instead of dropping
/// the records behind it.
#[test]
fn a_damaged_segment_header_in_front_of_frames_is_refused_as_corrupt() {
    for byte in [0, 8, 24, 32, 35] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        for payload in [b"one", b"two"] {
            let _ = store
                .commit(payload, Durability::StrictFullSync, ())
                .unwrap();
        }
        drop(store);
        let segment = "wal/0000000000000001.wal";
        let flipped = disk.contents(segment).unwrap()[byte] ^ 0x10;
        assert!(disk.corrupt(segment, byte, &[flipped]));
        let refused = worth_store::Store::open(worth_store::RamMedia::new(&disk), config(1));
        assert!(
            matches!(refused, Err(Error::Corrupt { .. })),
            "byte {byte}: {:?}",
            refused.err()
        );
    }
}
