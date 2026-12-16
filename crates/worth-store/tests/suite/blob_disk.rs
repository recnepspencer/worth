//! Finding blob bytes on a `RamDisk` by their content, for tests that rot
//! them: a test names what it corrupts by its bytes, and only learns that
//! they live in some segment file.

use sha2::{Digest, Sha256};
use worth_store::{crc32c, BlobId, Media, RamDisk, RamMedia};

pub const SEGMENTS: &str = "blobs/segments";

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Every segment file, in name order.
pub fn segment_files(disk: &RamDisk) -> Vec<String> {
    RamMedia::new(disk)
        .list(SEGMENTS)
        .unwrap()
        .into_iter()
        .filter(|file| file.ends_with(".seg"))
        .map(|file| format!("{SEGMENTS}/{file}"))
        .collect()
}

/// Every place `needle` occurs in a segment file.
pub fn occurrences(disk: &RamDisk, needle: &[u8]) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for name in segment_files(disk) {
        let bytes = disk.contents(&name).unwrap();
        for at in 0..bytes.len().saturating_sub(needle.len() - 1) {
            if bytes[at..].starts_with(needle) {
                found.push((name.clone(), at));
            }
        }
    }
    found
}

/// The one place `needle` is stored.
pub fn locate(disk: &RamDisk, needle: &[u8]) -> (String, usize) {
    let found = occurrences(disk, needle);
    let [one] = found.as_slice() else {
        panic!("expected one copy of the needle, found {found:?}");
    };
    one.clone()
}

/// Where `blob`'s object frame lies: its segment, the offset of the
/// frame's `u32` length and the offset just past its CRC32C. An object
/// frame is that length, a kind byte, the blob id, the committing lease,
/// then the record (its `u64` length, a `u32` chunk count and the chunk
/// ids), and a CRC32C of everything before it.
pub fn object_frame(disk: &RamDisk, blob: BlobId) -> (String, usize, usize) {
    let (segment, at) = locate(disk, &blob.to_bytes());
    let start = at - 5;
    let bytes = disk.contents(&segment).unwrap();
    let declared = u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap()) as usize;
    (segment, start, start + 4 + declared + 4)
}

/// Overwrites `value` at `field` bytes into the blob's object record and
/// reseals the frame's checksum, so the record stays well-formed but lies.
pub fn rewrite_record(disk: &RamDisk, blob: BlobId, field: usize, value: &[u8]) {
    let (segment, start, end) = object_frame(disk, blob);
    let field = start + 45 + field;
    let mut bytes = disk.contents(&segment).unwrap();
    bytes[field..field + value.len()].copy_from_slice(value);
    let crc = crc32c(&bytes[start..end - 4]);
    assert!(disk.corrupt(&segment, field, value));
    assert!(disk.corrupt(&segment, end - 4, &crc.to_le_bytes()));
}

/// Matchers for [`crate::ScriptedMedia::stopping_at_named`].
pub fn is_segment(name: &str) -> bool {
    name.starts_with("blobs/segments/") && name.ends_with(".seg")
}

pub fn is_segment_index(name: &str) -> bool {
    name.starts_with("blobs/segments/") && name.ends_with(".idx")
}

pub fn is_lease_log(name: &str) -> bool {
    name.starts_with("blobs/leases/")
}

/// Every lease log and its length.
pub fn lease_logs(disk: &RamDisk) -> Vec<u64> {
    let media = RamMedia::new(disk);
    let names = media.list("blobs/leases").unwrap();
    names
        .iter()
        .map(|name| {
            media
                .stat(&format!("blobs/leases/{name}"))
                .unwrap()
                .unwrap()
        })
        .collect()
}
