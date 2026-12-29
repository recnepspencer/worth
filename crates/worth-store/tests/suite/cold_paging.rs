//! Undo roots kept on the media and paged back in under a tight envelope.

use worth_store::{Durability, PageRef, RamDisk, RootPin, StorageBudgetEnvelope, Store};

use crate::{config, home, open_ram};

const VERSIONS: usize = 100;
const LEAVES: usize = 8;

fn leaf(version: usize, index: usize) -> Vec<u8> {
    format!("v{version:03}-leaf{index}-")
        .into_bytes()
        .repeat(250)
}

/// Builds `VERSIONS` path-copied trees (each replaces one leaf of the last)
/// and pins every root as an undo state.
fn undo_history(store: &Store) -> (Vec<RootPin>, Vec<[usize; LEAVES]>) {
    let pages = store.pages();
    let mut leaves: Vec<PageRef> = (0..LEAVES)
        .map(|index| pages.write(&leaf(0, index), &[]).unwrap())
        .collect();
    let mut owners = [0; LEAVES];
    let (mut pins, mut versions) = (Vec::new(), Vec::new());
    for version in 0..VERSIONS {
        if version > 0 {
            let index = version % LEAVES;
            leaves[index] = pages.write(&leaf(version, index), &[]).unwrap();
            owners[index] = version;
        }
        let root = pages
            .write(format!("root {version}").as_bytes(), &leaves)
            .unwrap();
        pins.push(pages.pin_root(root).unwrap());
        versions.push(owners);
        let _ = store
            .commit(
                &(version as u64).to_le_bytes(),
                Durability::CheckpointSync,
                (),
            )
            .unwrap();
        if version % 25 == 24 {
            store.checkpoint(&[root], store.last_lsn()).unwrap();
        }
    }
    (pins, versions)
}

#[test]
fn one_hundred_pinned_undo_roots_page_back_in_cold_under_a_tight_envelope() {
    let envelope = StorageBudgetEnvelope::new(64 << 10, 16 << 10, 16 << 10, 64 << 10).unwrap();
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(envelope));
    let (pins, versions) = undo_history(&store);
    let latest = pins.last().unwrap().root();
    store.checkpoint(&[latest], store.last_lsn()).unwrap();
    let before = store.media_counters();
    for (version, (pin, owners)) in pins.iter().zip(&versions).enumerate().rev() {
        let root = pin.read(pin.root()).unwrap();
        assert_eq!(&*root, format!("root {version}").as_bytes());
        for (index, child) in store
            .pages()
            .children(pin.root())
            .unwrap()
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                &*pin.read(child).unwrap(),
                leaf(owners[index], index).as_slice(),
                "v{version} leaf {index}"
            );
        }
        let stats = store.pages().cache_pool().stats();
        assert!(
            stats.resident_bytes <= envelope.cache_bytes(),
            "{} bytes resident",
            stats.resident_bytes
        );
    }
    let paged = store.media_counters().since(&before);
    assert!(
        paged.read_bytes > envelope.cache_bytes(),
        "the history outgrew the cache and paged back in"
    );
    assert!(
        paged.reads >= VERSIONS as u64 * 3 / 4,
        "most superseded leaves were cold: {} reads",
        paged.reads
    );

    let oldest = pins[0].root();
    drop(pins);
    let receipt = store.reclaim_pages(&[latest], store.last_lsn()).unwrap();
    assert_eq!(
        receipt.retired_pages,
        2 * (VERSIONS - 1),
        "every superseded root and leaf is reclaimed"
    );
    assert!(
        store.pages().read(oldest).is_err(),
        "an unpinned undo root is gone after the checkpoint"
    );
}

#[test]
fn checkpointed_roots_survive_reopen_and_read_back_from_the_media() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let child = store.pages().write(b"child", &[]).unwrap();
    let root = store.pages().write(b"root", &[child]).unwrap();
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);
    disk.crash();
    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.roots(), [root]);
    assert_eq!(store.pages().children(root).unwrap(), [child]);
    assert_eq!(&*store.pages().read(child).unwrap(), b"child");
    assert!(store.media_counters().reads >= 2);
}

/// Regression for `WORTH_DST_SEED=199 cargo test --release -p dst-court
/// relational_home_dst`: a cold page read into a shard whose slice of the
/// cache is held by a dirty frame was refused with `CacheSaturated`, while
/// the store sat far under its dirty budget. Residency is an optimization;
/// the read is served whether or not its frame stays resident.
#[test]
fn a_cold_read_into_a_shard_held_by_a_dirty_frame_is_served() {
    let envelope = StorageBudgetEnvelope::new(64 << 10, 0, 64 << 10, 64 << 10).unwrap();
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(envelope));
    let cold = store.pages().write(&[7; 3000], &[]).unwrap();
    store.checkpoint(&[cold], store.last_lsn()).unwrap();
    drop(store);
    let (store, _) = open_ram(&disk, config(1).with_envelope(envelope));
    let pages = store.pages();
    let shard = pages.cache_pool().shard_of(home(1), cold.slot());
    // Four 4,000-byte dirty frames leave no room for the cold frame.
    for _ in 0..4 {
        while pages
            .cache_pool()
            .shard_of(home(1), pages.write(&[9; 4000], &[]).unwrap().slot())
            != shard
        {}
    }
    assert_eq!(&*pages.read(cold).unwrap(), &[7; 3000][..]);
    let stats = pages.cache_pool().stats();
    assert!(stats.resident_bytes <= envelope.cache_bytes());
}
