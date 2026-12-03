use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::*;

const OBLIGATION_MAGIC: &[u8] = b"WQOBL001";
const REDO: &[u8] = b"store.physical.wal.canonical-redo.v3";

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
        let mut redo = &bytes[start + REDO.len()..];
        let record_count = integer(&mut redo);
        for _ in 0..record_count {
            take(&mut redo, 4 + 8); // Record ordinal and LSN.
            let target_count = integer(&mut redo);
            for _ in 0..target_count {
                field(&mut redo);
                take(&mut redo, 32); // Resulting frame digest.
            }
            count += field(&mut redo)
                .windows(OBLIGATION_MAGIC.len())
                .filter(|part| *part == OBLIGATION_MAGIC)
                .count();
        }
        field(&mut redo); // Recovery projection, including its independent wire version.
        bytes = redo;
    }
    count
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> &'a [u8] {
    let (field, remaining) = bytes.split_at(length);
    *bytes = remaining;
    field
}

fn field<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let length = usize::try_from(integer(bytes)).unwrap();
    take(bytes, length)
}

fn integer(bytes: &mut &[u8]) -> u64 {
    u64::from_le_bytes(take(bytes, 8).try_into().unwrap())
}
