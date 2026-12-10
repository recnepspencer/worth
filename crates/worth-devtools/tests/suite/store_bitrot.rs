//! One flipped byte in a persisted blob chunk is found by `scrub` and by
//! `verify`, which name the exact chunk and exit non-zero; one in a blob's
//! object record fails `verify` the same way. Neither repairs or otherwise
//! touches the directory. The test finds the bytes it rots by content, in
//! whichever segment file holds them.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use worth_devtools::{CheckStatus, StoreDirectory};

use super::fixture::{cli, closed_directory_home, snapshot, TempDir};

/// The blob `closed_directory_home` uploads.
fn uploaded() -> Vec<u8> {
    (0..100_000u32)
        .map(|at| u8::try_from(at % 251).expect("a byte"))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The one segment file holding `needle`, and where.
fn locate(root: &Path, needle: &[u8]) -> (PathBuf, usize) {
    let mut found = Vec::new();
    for (path, _) in snapshot(&root.join("blobs").join("segments")) {
        if path.extension().is_none_or(|extension| extension != "seg") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("reads the segment");
        let hits = (0..bytes.len().saturating_sub(needle.len() - 1))
            .filter(|&at| bytes.get(at..).is_some_and(|rest| rest.starts_with(needle)));
        found.extend(hits.map(|at| (path.clone(), at)));
    }
    assert_eq!(found.len(), 1, "one stored copy, found {found:?}");
    found.remove(0)
}

/// Flips the low bit of byte `at` of `file`.
fn rot(file: &Path, at: usize) {
    let mut bytes = std::fs::read(file).expect("reads the file");
    let byte = bytes.get_mut(at).expect("the byte is in the file");
    *byte ^= 0x01;
    std::fs::write(file, &bytes).expect("rots one bit");
}

#[test]
fn one_flipped_chunk_byte_fails_scrub_and_verify_naming_that_chunk() {
    let dir = TempDir::new("bitrot");
    closed_directory_home(&dir);
    let mut first = uploaded();
    first.truncate(64 * 1024);
    let (segment, at) = locate(&dir.0, &first);
    rot(&segment, at + 100);
    let name = hex(&first);
    let before = snapshot(&dir.0);

    let scrub = StoreDirectory::new(&dir.0)
        .scrub(64 * 1024)
        .expect("scrubs");
    assert_eq!(scrub.corrupt_chunks, vec![name.clone()]);
    assert!(!scrub.clean());
    let verify = StoreDirectory::new(&dir.0).verify().expect("verifies");
    let blobs = verify
        .checks
        .iter()
        .find(|check| check.name == "blobs")
        .expect("a blob check");
    assert_eq!(blobs.status, CheckStatus::Fail);
    assert!(
        blobs.failures.contains(&format!("chunk {name}")),
        "{:?}",
        blobs.failures
    );
    assert!(!verify.passed());

    let (code, json) = cli(&["store", "scrub", dir.0.to_str().expect("UTF-8"), "--json"]);
    assert_eq!(code, 1, "{json}");
    assert!(
        json.starts_with("{\"clean\":false")
            && json.contains(&format!("\"corrupt_chunks\":[\"{name}\"]")),
        "{json}"
    );
    let (code, json) = cli(&["store", "verify", dir.0.to_str().expect("UTF-8"), "--json"]);
    assert_eq!(code, 1, "{json}");
    assert!(
        json.starts_with("{\"passed\":false") && json.contains(&format!("chunk {name}")),
        "{json}"
    );
    assert_eq!(
        snapshot(&dir.0),
        before,
        "the rotten chunk stays where it was: the tools report, never repair"
    );
}

#[test]
fn one_flipped_object_byte_fails_verify_naming_that_blob() {
    let dir = TempDir::new("object-rot");
    closed_directory_home(&dir);
    let blob: [u8; 32] = Sha256::digest(uploaded()).into();
    let (segment, at) = locate(&dir.0, &blob);
    // Past the blob id and the committing lease: the record's length.
    rot(&segment, at + 40);
    let name = hex(&uploaded());
    let before = snapshot(&dir.0);

    let (code, json) = cli(&["store", "verify", dir.0.to_str().expect("UTF-8"), "--json"]);
    assert_eq!(code, 1, "a failed check, not an error: {json}");
    assert!(
        json.starts_with("{\"passed\":false") && json.contains(&format!("blob {name}")),
        "{json}"
    );
    assert_eq!(snapshot(&dir.0), before);
}
