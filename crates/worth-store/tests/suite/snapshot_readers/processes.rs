//! Independent processes on one directory: writers that commit, checkpoint
//! and reopen, and readers that open a snapshot and read it cold.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use worth_store::{
    BlobId, Durability::StrictFullSync, Error, FsMedia, ReclaimLimits, SnapshotDirectory, Store,
};

use super::{open, publish, small_blobs, Reader, LEAVES};
use crate::suite::blob_segment_compaction::CHUNK;
use crate::{config, scratch_dir, Seed};

const ROLE: &str = "WORTH_STORE_SNAPSHOT_ROLE";
const DIR: &str = "WORTH_STORE_SNAPSHOT_DIR";
const READERS: usize = 4;

/// Runs this test again in a process of its own, as `role`.
fn spawn(test: &str, role: &str, dir: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture"])
        .env(ROLE, role)
        .env(DIR, dir)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn role() -> Option<(String, PathBuf)> {
    let dir = std::env::var_os(DIR)?;
    Some((std::env::var(ROLE).unwrap(), dir.into()))
}

fn finished(children: Vec<Child>) {
    let statuses: Vec<_> = children
        .into_iter()
        .map(|mut child| child.wait().unwrap())
        .collect();
    assert!(
        statuses.iter().all(|status| status.success()),
        "{statuses:?}"
    );
}

/// Reads whole snapshots until `done` exists, and names every refusal.
/// Later opens answer the same or a newer version.
fn read_until(done: &Path, read: impl Fn() -> Result<u64, Error>) {
    let (mut reads, mut newest, mut refused) = (0, 0, Vec::new());
    while !done.exists() || reads == 0 {
        reads += 1;
        match read() {
            Ok(version) => {
                assert!(version >= newest, "a later open answered an older revision");
                newest = version;
            }
            Err(error) => refused.push(error.to_string()),
        }
    }
    let first = refused.first();
    assert!(
        refused.is_empty(),
        "{} of {reads} reads: {first:?}",
        refused.len()
    );
}

#[test]
fn readers_in_other_processes_never_lose_a_page_to_a_committing_writer() {
    if let Some((role, dir)) = role() {
        let done = dir.with_extension("done");
        if role == "reader" {
            return read_until(&done, || Reader::open(&dir)?.version());
        }
        for round in 0..6 {
            let writer = open(&dir);
            for step in 0..8 {
                publish(&writer, 2 + round * 8 + step, LEAVES);
            }
        }
        return std::fs::write(done, []).unwrap();
    }
    let dir = scratch_dir("snapshot-processes").join("store");
    publish(&open(&dir), 1, LEAVES);
    let test = "suite::snapshot_readers::processes::readers_in_other_processes_never_lose_a_page_to_a_committing_writer";
    let mut children: Vec<_> = (0..READERS).map(|_| spawn(test, "reader", &dir)).collect();
    children.push(spawn(test, "writer", &dir));
    finished(children);
    assert_eq!(Reader::open(&dir).unwrap().version(), Ok(49));
}

/// Opens as the writer when the lease is free and publishes derived state,
/// as a command that warms caches does; otherwise only reads.
fn warm_or_read(dir: &Path) {
    match Store::open(FsMedia::open(dir).unwrap(), config(3)) {
        Ok((writer, _)) => publish(&writer, 1, LEAVES),
        Err(Error::WriterLocked) => {}
        Err(error) => panic!("{error}"),
    }
    assert_eq!(Reader::open(dir).unwrap().version(), Ok(1));
}

#[test]
fn processes_that_only_read_never_disturb_each_other_when_some_open_as_writers() {
    if let Some((role, dir)) = role() {
        for _ in 0..12 {
            match role.as_str() {
                "warm" => warm_or_read(&dir),
                _ => assert_eq!(Reader::open(&dir).and_then(|r| r.version()), Ok(1)),
            }
        }
        return;
    }
    let dir = scratch_dir("snapshot-mixed-processes").join("store");
    publish(&open(&dir), 1, LEAVES);
    let test = "suite::snapshot_readers::processes::processes_that_only_read_never_disturb_each_other_when_some_open_as_writers";
    let roles = ["read", "read", "warm", "warm"];
    finished(roles.map(|role| spawn(test, role, &dir)).into());
}

/// Publishes a root naming the live blobs after `version`, then collects.
fn publish_blobs(store: &Store, version: u64, live: &VecDeque<BlobId>) {
    let mut root = version.to_le_bytes().to_vec();
    root.extend(live.iter().flat_map(|blob| blob.to_bytes()));
    let root = store.pages().write(&root, &[]).unwrap();
    drop(store.commit(b"names them", StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    let live: Vec<_> = live.iter().copied().collect();
    for _ in 0..2 {
        let limits = ReclaimLimits::UNBOUNDED;
        store.blobs().reclaim_within_budget(&live, limits).unwrap();
    }
}

/// The version a snapshot names, once every blob it names has verified.
fn read_blobs(dir: &Path) -> Result<u64, Error> {
    let directory = SnapshotDirectory::open(dir)?;
    let (store, root) = Store::open_snapshot(directory, small_blobs(), |_, roots, _| {
        Ok::<_, Error>(roots[0])
    })?;
    let root = store.pages().read(root)?;
    let (version, blobs) = root.split_at(8);
    for blob in blobs.chunks(32) {
        let id = BlobId::from_bytes(blob.try_into().unwrap());
        store.blobs().read_all(id)?;
    }
    Ok(u64::from_le_bytes(version.try_into().unwrap()))
}

#[test]
fn readers_in_other_processes_keep_every_blob_through_collection_and_compaction() {
    let open = |dir: &Path| {
        Store::open(FsMedia::open(dir).unwrap(), small_blobs())
            .unwrap()
            .0
    };
    let put = |store: &Store, live: &mut VecDeque<BlobId>, seed: u64| {
        // Neighbours in one segment die at different times, so it compacts.
        let bytes = Seed::new(seed).bytes(CHUNK);
        live.push_back(store.blobs().put(&bytes).unwrap());
        if live.len() > 12 {
            let victim = live.remove(seed as usize * 5 % 12);
            assert!(victim.is_some());
        }
    };
    if let Some((role, dir)) = role() {
        let done = dir.with_extension("done");
        if role == "reader" {
            return read_until(&done, || read_blobs(&dir));
        }
        let (writer, mut live) = (open(&dir), VecDeque::new());
        for version in 2..80 {
            put(&writer, &mut live, version);
            publish_blobs(&writer, version, &live);
        }
        return std::fs::write(done, []).unwrap();
    }
    let dir = scratch_dir("snapshot-blob-processes").join("store");
    publish_blobs(&open(&dir), 1, &VecDeque::new());
    let test = "suite::snapshot_readers::processes::readers_in_other_processes_keep_every_blob_through_collection_and_compaction";
    let mut children: Vec<_> = (0..READERS).map(|_| spawn(test, "reader", &dir)).collect();
    children.push(spawn(test, "writer", &dir));
    finished(children);
    assert_eq!(read_blobs(&dir).unwrap(), 79);
}
