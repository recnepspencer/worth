//! One flipped byte in a persisted blob chunk is found by `scrub` and by
//! `verify`, which name the exact chunk and exit non-zero; one in a blob's
//! object file fails `verify` the same way. Neither repairs or otherwise
//! touches the directory.

use std::path::{Path, PathBuf};

use worth_devtools::{CheckStatus, StoreDirectory};

use super::fixture::{cli, closed_directory_home, snapshot, TempDir};

/// Every persisted file under `blobs/<kind>/abc/abc…`, in name order.
fn blob_files(root: &Path, kind: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = snapshot(&root.join("blobs").join(kind))
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    files.sort();
    files
}

/// Flips the low bit of byte `at` of `file`; returns the file's hex name.
fn rot(file: &Path, at: impl FnOnce(usize) -> usize) -> String {
    let mut bytes = std::fs::read(file).expect("reads the file");
    let at = at(bytes.len());
    let byte = bytes.get_mut(at).expect("the byte is in the file");
    *byte ^= 0x01;
    std::fs::write(file, &bytes).expect("rots one bit");
    (file.file_name().and_then(|name| name.to_str()))
        .expect("a hex name")
        .to_owned()
}

#[test]
fn one_flipped_chunk_byte_fails_scrub_and_verify_naming_that_chunk() {
    let dir = TempDir::new("bitrot");
    closed_directory_home(&dir);
    let chunks = blob_files(&dir.0, "chunks");
    assert_eq!(chunks.len(), 2);
    let name = rot(chunks.first().expect("a chunk"), |_| 100);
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
    let objects = blob_files(&dir.0, "objects");
    assert_eq!(objects.len(), 1);
    let name = rot(objects.first().expect("an object"), |len| len / 2);
    let before = snapshot(&dir.0);

    let (code, json) = cli(&["store", "verify", dir.0.to_str().expect("UTF-8"), "--json"]);
    assert_eq!(code, 1, "a failed check, not an error: {json}");
    assert!(
        json.starts_with("{\"passed\":false") && json.contains(&format!("blob {name}")),
        "{json}"
    );
    assert_eq!(snapshot(&dir.0), before);
}
