use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::*;

const OBLIGATION_MAGIC: &[u8] = b"WQOBL001";
const REDO: &[u8] = b"store.physical.wal.canonical-redo.v3";
const PROJECTION: &[u8] = b"store.physical.recovery-projection.v17";

#[test]
fn plain_commits_append_zero_obligation_frames_to_directory_wal() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(&location, StoreCommitDurability::StrictFullSync, execution);

    let present = wal_file_sizes(&location);
    assert!(
        count_obligation_frames(&present, &BTreeMap::new()) > 0,
        "the WAL observer sees the genuine installed program's obligation"
    );
    for key in 1..=4 {
        let before = wal_file_sizes(&location);
        commit(&home, key, 20 + key);
        let after = wal_file_sizes(&location);
        assert!(
            after
                .iter()
                .any(|(file, &size)| size > *before.get(file).unwrap_or(&0)),
            "the ordinary commit appended to the WAL"
        );
        assert_eq!(count_obligation_frames(&after, &before), 0);
    }
    home.close(&execution)
        .expect("Home closes cleanly")
        .reclaim();
}

fn wal_file_sizes(location: &Path) -> BTreeMap<PathBuf, u64> {
    std::fs::read_dir(location.join("families").join("wal"))
        .expect("a Directory Home has WAL segments")
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.path(), entry.metadata().unwrap())
        })
        .filter(|(_, metadata)| metadata.is_file())
        .map(|(path, metadata)| (path, metadata.len()))
        .collect()
}

fn count_obligation_frames(
    current: &BTreeMap<PathBuf, u64>,
    previous: &BTreeMap<PathBuf, u64>,
) -> usize {
    current
        .iter()
        .map(|(path, &length)| {
            let offset = *previous.get(path).unwrap_or(&0);
            if length <= offset {
                return 0;
            }
            let mut file = std::fs::File::open(path).unwrap();
            file.seek(SeekFrom::Start(offset)).unwrap();
            let mut bytes = Vec::new();
            file.take(length - offset).read_to_end(&mut bytes).unwrap();
            count_in_redo(&bytes)
        })
        .sum()
}

// The recovery projection may materialize an inline page containing prior
// entries. Only the canonical redo records describe newly appended records.
fn count_in_redo(mut bytes: &[u8]) -> usize {
    let mut count = 0;
    while let Some(start) = bytes.windows(REDO.len()).position(|part| part == REDO) {
        let redo = &bytes[start + REDO.len()..];
        let end = redo
            .windows(PROJECTION.len())
            .position(|part| part == PROJECTION)
            .expect("canonical record redo carries its materialized recovery projection");
        count += redo[..end]
            .windows(OBLIGATION_MAGIC.len())
            .filter(|part| *part == OBLIGATION_MAGIC)
            .count();
        bytes = &redo[end + PROJECTION.len()..];
    }
    count
}
