//! A read-only snapshot of a live directory reads the whole revision it
//! opened, cold, however many checkpoints, collections and reopens its
//! writer runs meanwhile, and gives the space back once it is dropped.

mod blobs;
mod processes;

use std::fs;
use std::path::Path;

use worth_store::{
    Durability::StrictFullSync, Error, FsMedia, PageRef, RecoveryReader, SnapshotDirectory, Store,
    StoreConfig,
};

use crate::{config, scratch_dir};

/// More leaves than the prefix an open reads of the page index describes,
/// so reading a whole tree goes back to the index file.
const LEAVES: u64 = 400;

fn page(version: u64, leaf: u64) -> Vec<u8> {
    [version.to_le_bytes(), leaf.to_le_bytes()]
        .concat()
        .repeat(20)
}

fn open(dir: &Path) -> Store {
    Store::open(FsMedia::open(dir).unwrap(), config(3))
        .unwrap()
        .0
}

/// Publishes a checkpoint whose one root links to `leaves` pages of `version`.
fn publish(store: &Store, version: u64, leaves: u64) {
    let pages = store.pages();
    let children: Vec<PageRef> = (0..leaves)
        .map(|leaf| pages.write(&page(version, leaf), &[]).unwrap())
        .collect();
    let root = pages.write(&version.to_le_bytes(), &children).unwrap();
    let covered = store
        .commit(&version.to_le_bytes(), StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    store.checkpoint(&[root], covered.lsn()).unwrap();
}

/// Publishes a checkpoint whose one root links to `leaves` pages of `version`,
/// running explicit reachability reclamation so snapshot-released slots return.
fn publish_reclaiming(store: &Store, version: u64, leaves: u64) {
    let pages = store.pages();
    let children: Vec<PageRef> = (0..leaves)
        .map(|leaf| pages.write(&page(version, leaf), &[]).unwrap())
        .collect();
    let root = pages.write(&version.to_le_bytes(), &children).unwrap();
    let covered = store
        .commit(&version.to_le_bytes(), StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    store.reclaim_pages(&[root], covered.lsn()).unwrap();
}

/// A snapshot that has read nothing but what its open needs.
struct Reader {
    store: Store,
    root: PageRef,
}

impl Reader {
    fn open(dir: &Path) -> Result<Self, Error> {
        let root = |_: RecoveryReader, roots: &[PageRef], _: &[_]| Ok::<_, Error>(roots[0]);
        let (store, root) = Store::open_snapshot(SnapshotDirectory::open(dir)?, config(3), root)?;
        Ok(Self { store, root })
    }

    /// The version every page of the tree carries.
    fn version(&self) -> Result<u64, Error> {
        let pages = self.store.pages();
        let version = u64::from_le_bytes((*pages.read(self.root)?).try_into().unwrap());
        for (leaf, child) in (0..).zip(pages.children(self.root)?) {
            assert_eq!(*pages.read(child)?, page(version, leaf));
        }
        Ok(version)
    }
}

fn indexes(dir: &Path) -> usize {
    fs::read_dir(dir.join("pages"))
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("index-")
        })
        .count()
}

fn slots_len(dir: &Path) -> u64 {
    fs::metadata(dir.join("pages/slots.dat")).unwrap().len()
}

#[test]
fn a_cold_snapshot_outlives_every_later_checkpoint_and_returns_its_space() {
    let dir = scratch_dir("snapshot-outlives-checkpoints");
    let writer = open(&dir);
    publish_reclaiming(&writer, 1, LEAVES);
    let first = Reader::open(&dir).unwrap();
    publish_reclaiming(&writer, 2, LEAVES);
    publish_reclaiming(&writer, 3, LEAVES);
    let third = Reader::open(&dir).unwrap();
    for version in 4..8 {
        publish_reclaiming(&writer, version, LEAVES);
    }
    assert_eq!(first.version(), Ok(1));
    assert_eq!(third.version(), Ok(3));
    assert_eq!(
        indexes(&dir),
        3,
        "one index per held revision and the current"
    );
    // Revisions nobody holds were reused between the two that are held.
    let held = slots_len(&dir);
    assert!(held < 6 * (LEAVES + 1) * 4_096, "{held}");
    drop(first);
    publish_reclaiming(&writer, 8, LEAVES);
    assert_eq!(indexes(&dir), 2);
    assert_eq!(third.version(), Ok(3));
    drop(third);
    for version in 9..12 {
        publish_reclaiming(&writer, version, LEAVES);
    }
    assert_eq!(indexes(&dir), 1);
    assert!(slots_len(&dir) <= held);
    assert_eq!(Reader::open(&dir).unwrap().version(), Ok(11));
}

#[test]
fn a_handle_that_outlives_its_snapshot_store_still_protects_its_pages() {
    let dir = scratch_dir("snapshot-handle");
    let writer = open(&dir);
    publish(&writer, 1, LEAVES);
    let Reader { store, root } = Reader::open(&dir).unwrap();
    let pages = store.pages().clone();
    drop(store);
    for version in 2..5 {
        publish(&writer, version, LEAVES);
    }
    assert_eq!(pages.children(root).unwrap().len() as u64, LEAVES);
    assert_eq!(indexes(&dir), 2);
    drop(pages);
    publish(&writer, 5, LEAVES);
    assert_eq!(indexes(&dir), 1);
}

#[test]
fn a_reopened_writer_keeps_the_pages_older_snapshots_hold() {
    let dir = scratch_dir("snapshot-writer-reopen");
    let writer = open(&dir);
    publish(&writer, 1, LEAVES);
    let held = Reader::open(&dir).unwrap();
    publish(&writer, 2, LEAVES);
    drop(writer);
    for version in 3..7 {
        let writer = open(&dir);
        publish(&writer, version, LEAVES);
    }
    assert_eq!(held.version(), Ok(1));
    drop(held);
    drop(open(&dir));
    assert_eq!(indexes(&dir), 1, "an open removes what no reader holds");
}

/// A reader can be stopped between opening its index and sharing it, so the
/// writer finds the index free and deletes it with the reader's handle open.
#[test]
fn a_writer_keeps_committing_past_readers_that_opened_an_index_and_never_shared_it() {
    let dir = scratch_dir("snapshot-unshared-index");
    let writer = open(&dir);
    publish(&writer, 1, 2);
    let mut stalled = Vec::new();
    for version in 2..6 {
        let index = dir.join(format!("pages/index-{:016x}", version - 1));
        stalled.push(fs::File::open(&index).unwrap());
        publish(&writer, version, 2);
        assert!(!index.try_exists().unwrap());
        assert_eq!(indexes(&dir), 1);
    }
    drop(writer);
    let writer = open(&dir);
    publish(&writer, 6, 2);
    assert_eq!(Reader::open(&dir).unwrap().version(), Ok(6));
    drop(stalled);
}

#[test]
fn slots_cut_from_the_tail_are_neither_truncated_nor_rewritten_under_a_snapshot() {
    let dir = scratch_dir("snapshot-tail");
    let writer = open(&dir);
    publish_reclaiming(&writer, 1, LEAVES);
    let held = Reader::open(&dir).unwrap();
    // The live pages move to the front, so the index drops the long tail.
    publish_reclaiming(&writer, 2, 2);
    publish_reclaiming(&writer, 3, 2);
    assert_eq!(held.version(), Ok(1));
    // Then the table grows back over the slots it dropped.
    publish_reclaiming(&writer, 4, 2 * LEAVES);
    drop(writer);
    let writer = open(&dir);
    publish_reclaiming(&writer, 5, 2 * LEAVES);
    let (tail, grown) = (Reader::open(&dir).unwrap(), slots_len(&dir));
    assert_eq!((held.version(), tail.version()), (Ok(1), Ok(5)));
    drop((held, tail));
    for version in 6..9 {
        publish_reclaiming(&writer, version, 2);
    }
    assert!(
        slots_len(&dir) < grown / 10,
        "the tail is cut once released"
    );
    assert_eq!(Reader::open(&dir).unwrap().version(), Ok(8));
}

#[test]
fn a_checkpoint_published_during_the_rebuild_neither_restarts_nor_disturbs_it() {
    let dir = scratch_dir("snapshot-rebuild");
    let writer = open(&dir);
    publish(&writer, 1, LEAVES);
    let rebuilds = std::cell::Cell::new(0);
    let directory = SnapshotDirectory::open(&dir).unwrap();
    let (store, root) = Store::open_snapshot(directory, config(3), |_, roots, _| {
        rebuilds.set(rebuilds.get() + 1);
        for version in 0..12 {
            publish(&writer, 2 + version, LEAVES);
        }
        Ok::<_, Error>(roots[0])
    })
    .unwrap();
    assert_eq!(rebuilds.get(), 1);
    assert_eq!(Reader { store, root }.version(), Ok(1));
    assert_eq!(Reader::open(&dir).unwrap().version(), Ok(13));
}

fn small_blobs() -> StoreConfig {
    super::blob_segment_compaction::small_segments(25)
}

#[test]
fn mutating_a_read_only_snapshot_refuses_with_read_only_snapshot() {
    let dir = scratch_dir("snapshot-refuses-write");
    let settings =
        config(3).with_birth_source(|| Ok(worth_store::BirthKey::new([31; 32]).unwrap()));
    let writer = Store::open(FsMedia::open(&dir).unwrap(), settings)
        .unwrap()
        .0;
    assert!(writer.birth_key().unwrap().is_some());
    publish(&writer, 1, 4);
    let reader = Reader::open(&dir).unwrap();
    assert!(reader.store.birth_key().unwrap().is_none());
    assert_eq!(reader.store.reserve_epoch(), Err(Error::ReadOnlySnapshot));
    let commit = reader.store.commit(b"x", StrictFullSync, ());
    assert!(matches!(commit, Err(Error::ReadOnlySnapshot)), "{commit:?}");
    assert_eq!(
        reader.store.blobs().writer().err(),
        Some(Error::ReadOnlySnapshot)
    );
    let spec = Error::ReadOnlySnapshot.spec();
    assert_eq!(spec.code, "STORE_READ_ONLY_SNAPSHOT");
    assert!(Error::ReadOnlySnapshot
        .to_string()
        .contains("read-only snapshot"));
    assert!(spec.fix_hint.contains("writable"));
}
