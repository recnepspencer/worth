//! One flipped byte in a persisted blob chunk is found by `scrub` and by
//! `verify`, which name the exact chunk and exit non-zero, without
//! repairing or otherwise touching the directory.

use std::path::PathBuf;

use worth_devtools::{CheckStatus, StoreDirectory};

use super::fixture::{cli, closed_directory_home, snapshot, TempDir};

/// Every persisted chunk file (`blobs/chunks/abc/abc…`), in name order.
fn chunk_files(root: &std::path::Path) -> Vec<PathBuf> {
    let chunks = root.join("blobs").join("chunks");
    let mut files: Vec<PathBuf> = snapshot(&chunks)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    files.sort();
    files
}

#[test]
fn one_flipped_chunk_byte_fails_scrub_and_verify_naming_that_chunk() {
    let dir = TempDir::new("bitrot");
    closed_directory_home(&dir);
    let chunks = chunk_files(&dir.0);
    assert_eq!(chunks.len(), 2);
    let rotten = chunks.first().expect("a chunk").clone();
    let name = rotten
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a hex name")
        .to_owned();
    let mut bytes = std::fs::read(&rotten).expect("reads the chunk");
    let byte = bytes
        .get_mut(100)
        .expect("the chunk is longer than 100 bytes");
    *byte ^= 0x01;
    std::fs::write(&rotten, &bytes).expect("rots one bit");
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
