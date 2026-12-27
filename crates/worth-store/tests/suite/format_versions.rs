use worth_store::{crc32c, Durability, Error, Media, RamDisk, RamMedia, Store};

use super::acknowledged_wal::image;
use crate::{config, open_ram};

const INDEX: &str = "pages/index-0000000000000001";

// Exact first-checkpoint files emitted by 018da8496e12 for home [1; 16],
// with one root containing b"x", and with no pages, respectively.
const POPULATED: &[u8] = &[
    87, 82, 83, 84, 80, 73, 88, 50, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 1, 0, 0, 0, 41, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 114, 48, 158,
    210, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 1, 0, 0, 0, 0, 175, 124, 62, 142, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 128, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 214, 77, 137, 231,
];
const EMPTY: &[u8] = &[
    87, 82, 83, 84, 80, 73, 88, 50, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 218, 18, 95,
    8,
];

fn checkpoint(populated: bool) -> RamDisk {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let mut roots = Vec::new();
    if populated {
        roots.push(store.pages().write(b"x", &[]).unwrap());
    }
    store.checkpoint(&roots, store.last_lsn()).unwrap();
    disk
}

fn refusal(disk: &RamDisk, name: &str, bytes: &[u8]) -> Error {
    RamMedia::new(disk).atomic_replace(name, bytes).unwrap();
    let before = image(disk, "");
    let error = Store::open(RamMedia::new(disk), config(1))
        .err()
        .expect("open must refuse");
    assert_eq!(image(disk, ""), before);
    error
}

#[test]
fn older_page_indexes_report_the_format_before_the_checksum() {
    for bytes in [POPULATED, EMPTY] {
        let disk = checkpoint(bytes == POPULATED);
        let error = refusal(&disk, INDEX, bytes);
        assert_eq!(error.spec().code, "STORE_UNSUPPORTED_FORMAT", "{error}");
        let message = error.to_string();
        assert!(message.contains("WRSTPIX2") && message.contains("WRSTPIX3"));
        assert!(!message.contains("scrub") && !message.contains("corrupt"));
    }
}

#[test]
fn a_checksummed_manifest_without_a_durable_floor_is_unsupported() {
    let disk = RamDisk::new();
    drop(open_ram(&disk, config(1)));
    let mut old = disk.contents("manifest").unwrap();
    assert_eq!(&old[..8], b"WRSTMAN3");
    old[..8].copy_from_slice(b"WRSTMAN1");
    old.remove(80); // no role tag in the precut layout
    old.drain(36..44);
    old.truncate(old.len() - 4);
    old.extend(crc32c(&old).to_le_bytes());
    RamMedia::new(&disk)
        .atomic_replace("manifest", &old)
        .unwrap();
    let before = image(&disk, "");
    for _ in 0..2 {
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(1)),
            Err(Error::UnsupportedFormat { .. })
        ));
        assert_eq!(image(&disk, ""), before);
    }
}

#[test]
fn current_index_damage_including_version_bit_flips_is_corruption() {
    let disk = checkpoint(true);
    let original = disk.contents(INDEX).unwrap();
    assert_eq!(&original[..8], b"WRSTPIX3");
    for offset in 0..96 {
        for bit in 0..8 {
            let mut damaged = original.clone();
            damaged[offset] ^= 1 << bit;
            assert_eq!(
                refusal(&disk, INDEX, &damaged),
                Error::Corrupt {
                    name: INDEX.into(),
                    offset: 92,
                    reason: "checksum mismatch",
                },
                "byte {offset}, bit {bit}"
            );
        }
    }
}

#[test]
fn truncated_indexes_are_corrupt_even_with_a_recognizable_prefix() {
    let disk = checkpoint(false);
    let current = disk.contents(INDEX).unwrap();
    for (bytes, size) in [(current.as_slice(), 96), (EMPTY, 60)] {
        for len in [0, 7, 8, size - 1] {
            assert!(matches!(
                refusal(&disk, INDEX, &bytes[..len]),
                Error::Corrupt { .. }
            ));
        }
    }
}

#[test]
fn future_versions_are_refused_before_current_layout_validation() {
    let disk = checkpoint(true);
    let mut bytes = disk.contents(INDEX).unwrap();
    bytes[7] = b'4';
    bytes[20] ^= 1;
    assert!(
        matches!(refusal(&disk, INDEX, &bytes), Error::UnsupportedFormat {found, expected, ..}
        if &found == b"WRSTPIX4" && &expected == b"WRSTPIX3")
    );
}

#[test]
fn sibling_versions_are_refused_before_repair_or_rebuild() {
    for (magic, offset) in [
        (b"WRSTMAN3", 0),
        (b"WRSTWAL1", 0),
        (b"WRSTSIX3", 0),
        (b"WRSTSEG1", 5),
        (b"WRSTLSE3", 5),
    ] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&vec![42; 65536]).unwrap();
        writer.flush().unwrap();
        drop(writer);
        if magic == b"WRSTSIX3" {
            store.checkpoint(&[], store.last_lsn()).unwrap();
        }
        drop(store.commit(b"x", Durability::StrictFullSync, ()).unwrap());
        drop(store);
        let (name, mut bytes) = image(&disk, "")
            .into_iter()
            .find(|(_, bytes)| bytes.get(offset..offset + 8) == Some(magic.as_slice()))
            .unwrap_or_else(|| panic!("missing {magic:?}"));
        bytes[offset + 7] -= 1;
        // Exercise both a checksummed alternate version and a different
        // layout whose checksum the current reader cannot verify.
        let crc_at = match magic {
            b"WRSTWAL1" => 32,
            b"WRSTSEG1" => 21,
            b"WRSTLSE3" => 25,
            _ => bytes.len() - 4,
        };
        let crc = crc32c(&bytes[..crc_at]);
        bytes[crc_at..crc_at + 4].copy_from_slice(&crc.to_le_bytes());
        for _ in 0..2 {
            let error = refusal(&disk, &name, &bytes);
            assert!(
                matches!(&error, Error::UnsupportedFormat {expected, found, ..}
            if expected == magic && found == &bytes[offset..offset+8]),
                "{error}"
            );
            bytes[offset + 8] ^= 1;
        }
    }
}
