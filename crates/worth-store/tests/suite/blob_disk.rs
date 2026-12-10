//! Finding blob bytes on a `RamDisk` by their content, for tests that rot
//! them: a test names what it corrupts by its bytes, and only learns that
//! they live in some segment file.

use sha2::{Digest, Sha256};
use worth_store::{Media, RamDisk, RamMedia};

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
