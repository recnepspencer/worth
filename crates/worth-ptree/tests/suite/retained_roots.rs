//! Pre-checkpoint readers must not hold a second, unbounded copy of
//! history once the store has accepted and protected the row pages.

use std::sync::Arc;

use worth_ptree::{Count, Edit};

use crate::page_codec::Codec;
use crate::paged_store::{Fault, PageStore};
use crate::{stamp, Paged, PagedRows};

impl Codec for Arc<u64> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_ref().encode(out);
    }

    fn decode(input: &mut &[u8]) -> Option<Self> {
        u64::decode(input).map(Arc::new)
    }
}

#[test]
fn a_four_page_cache_serves_two_thousand_retained_versions_without_holding_their_leaves() {
    let store = PageStore::with_capacity(4);
    let mut tree = Paged::<u64, Arc<u64>, Count>::new(store.clone());
    let mut pins = Vec::new();
    for version in 1..=2_000 {
        let value = Arc::new(version);
        let original = Arc::downgrade(&value);
        tree = tree.insert(version, value).unwrap();
        tree.evict_on_flush(|store, request| request.install(store.clone(), ()));
        pins.push(tree.clone());
        assert!(original.upgrade().is_some());
        tree = tree.flush().unwrap();
        assert!(original.upgrade().is_none(), "dirty leaf kept at {version}");
    }
    for version in [1, 65, 1_999, 400, 2_000, 65] {
        let pin = &pins[version as usize - 1];
        assert_eq!(pin.len() as u64, version);
        assert_eq!(**pin.get(&version).unwrap().unwrap(), version);
        assert!(pin.get(&(version + 1)).unwrap().is_none());
        let mut keys = Vec::new();
        pin.visit(.., |_| true, |k, v| keys.push((*k, **v)))
            .unwrap();
        assert!(keys.into_iter().eq((1..=version).map(|k| (k, k))));
        assert_eq!(store.held_outside_cache(), 0);
    }
    let mut delta = Vec::new();
    pins[1_998]
        .diff(&tree, |key, _, _| {
            delta.push(*key);
            Ok(())
        })
        .unwrap();
    assert_eq!(delta, [2_000]);
}

#[test]
fn a_failed_write_or_abandoned_checkpoint_keeps_the_dirty_snapshot_readable() {
    let store = PageStore::default();
    let dirty = PagedRows::new(store.clone())
        .edit_batch((0..256).map(|k| Edit::Put(k, stamp(k))))
        .unwrap();
    let mut unprotected = dirty.clone();
    unprotected.evict_on_flush(|_, _| {});
    let mut tree = dirty;
    tree.evict_on_flush(|store, request| request.install(store.clone(), ()));
    let pin = tree.clone();
    store.fail_persists_after(1);
    assert!(matches!(tree.flush(), Err(Fault::Injected)));
    store.heal();
    assert!(unprotected.flush().unwrap().root_handle().is_some());
    store.fail_loads_after(0);
    for snapshot in [&pin, &unprotected] {
        assert!(snapshot.root_handle().is_none());
        assert_eq!(*snapshot.get(&64).unwrap().unwrap(), stamp(64));
    }
    let flushed = tree.flush().unwrap();
    assert_eq!(pin.root_handle(), flushed.root_handle());
    assert!(matches!(pin.get(&64), Err(Fault::Injected)));
    assert_eq!(*unprotected.get(&64).unwrap().unwrap(), stamp(64));
    store.heal();
    assert_eq!(*pin.get(&64).unwrap().unwrap(), stamp(64));
}

#[test]
fn an_in_flight_scan_finishes_and_new_reads_propagate_reload_errors() {
    let store = PageStore::with_capacity(4);
    let mut tree = PagedRows::new(store.clone())
        .edit_batch((0..512).map(|k| Edit::Put(k * 2, stamp(k))))
        .unwrap();
    tree.evict_on_flush(|store, request| request.install(store.clone(), ()));
    let pin = tree.clone();
    let mut iter = pin.iter();
    assert_eq!(iter.next().unwrap().unwrap(), (0, stamp(0)));
    tree.flush().unwrap();
    store.fail_loads_after(0);
    assert!(iter
        .map(Result::unwrap)
        .eq((1..512).map(|k| (k * 2, stamp(k)))));
    assert!(matches!(
        pin.visit(10..20, |_| true, |_, _| {}),
        Err(Fault::Injected)
    ));
    store.heal();
    let mut cursor = pin.range_cursor();
    assert_eq!(cursor.get(&2).unwrap(), Some(&stamp(1)));
    store.evict_all();
    store.fail_loads_after(0);
    assert_eq!(cursor.get(&4).unwrap(), Some(&stamp(2)));
    assert_eq!(cursor.get(&3).unwrap(), None);
    assert_eq!(cursor.get(&900), Err(Fault::Injected));
    store.heal();
    for key in (0..1_030).rev().chain(0..1_030) {
        let expected = (key < 1_024 && key % 2 == 0).then(|| stamp(key / 2));
        assert_eq!(cursor.get(&key).unwrap().copied(), expected);
    }
    drop(cursor);
    assert_eq!(store.held_outside_cache(), 0);
}

#[test]
fn a_range_cursor_keeps_its_shared_resident_path_across_publication() {
    let store = PageStore::default();
    let mut tree = PagedRows::new(store.clone())
        .edit_batch((0..512).map(|k| Edit::Put(k, stamp(k))))
        .unwrap();
    // A wave can keep a fixed tree's sample after its temporary cursor
    // drops. An evictable root can lend only while its cursor stays alive.
    let sample = tree.range_cursor().resident(&(1..=3)).unwrap();
    assert_eq!(sample[0], (1, stamp(1)));
    let mut fixed = tree.range_cursor();
    assert_eq!(fixed.get(&2).unwrap(), Some(&stamp(2)));
    assert_eq!(fixed.resident(&(1..=3)).unwrap(), sample);
    drop(fixed);
    tree.evict_on_flush(|store, request| request.install(store.clone(), ()));
    let mut cursor = tree.range_cursor();
    assert!(cursor.resident(&(1..=3)).is_none());
    assert_eq!(cursor.window(&(1..=3)).unwrap().len(), 3);
    tree.flush().unwrap();
    store.fail_loads_after(0);
    assert_eq!(cursor.window(&(4..=6)).unwrap()[0], (4, stamp(4)));
    assert_eq!(cursor.window(&(500..=502)).unwrap()[2], (502, stamp(502)));
    assert_eq!(cursor.get(&501).unwrap(), Some(&stamp(501)));
    assert!(tree.range_cursor().window(&(1..=3)).is_none());
}

#[test]
fn only_the_edited_path_is_written_again_and_later_edits_detach_from_its_pages() {
    let store = PageStore::with_capacity(4);
    let mut original = PagedRows::new(store.clone())
        .edit_batch((0..2048).map(|k| Edit::Put(k, stamp(1))))
        .unwrap();
    original.evict_on_flush(|store, request| request.install(store.clone(), ()));
    let concurrent = original.insert(0, stamp(2)).unwrap();
    let height = original.height().unwrap();
    original.flush().unwrap();
    drop(original);
    let before = store.counts();
    let checkpoint = concurrent.flush().unwrap();
    assert_eq!(store.since(before).persists, height as u64);
    let modified = concurrent.insert(2047, stamp(3)).unwrap().flush().unwrap();
    store.evict_all();
    assert_eq!(*modified.get(&0).unwrap().unwrap(), stamp(2));
    assert_eq!(*modified.get(&2047).unwrap().unwrap(), stamp(3));
    assert_eq!(*checkpoint.get(&2047).unwrap().unwrap(), stamp(1));
}

#[test]
fn parallel_lookups_keep_their_snapshot_across_eviction() {
    race_eviction(16);
    // A team wider than the pin table must share some counters safely.
    race_eviction(65);
}

fn race_eviction(readers: usize) {
    use std::sync::Barrier;
    use worth_ptree::PTree;

    let mut tree: PTree<u64, u64, Count> = PTree::default()
        .edit_batch((0..2048).map(|k| Edit::Put(2 * k, k + 1)))
        .unwrap();
    tree.evict_on_flush(|store, request| request.install(*store, ()));
    let start = Barrier::new(readers + 1);
    std::thread::scope(|scope| {
        for worker in 0..readers {
            let pin = tree.clone();
            let start = &start;
            scope.spawn(move || {
                // Hold the dirty path so other readers are guaranteed to overlap.
                let mut cursor = pin.range_cursor();
                start.wait();
                for i in 0..4096 {
                    let key = ((i * 7919 + worker) % 4096) as u64;
                    let expected = key.is_multiple_of(2).then_some(key / 2 + 1);
                    assert_eq!(pin.get(&key).unwrap().as_deref(), expected.as_ref());
                }
                assert_eq!(cursor.get(&2).unwrap(), Some(&2));
            });
        }
        start.wait();
        tree.flush().unwrap();
        assert!(tree.root_handle().is_some());
        assert_eq!(*tree.get(&4094).unwrap().unwrap(), 2048);
    });
}
