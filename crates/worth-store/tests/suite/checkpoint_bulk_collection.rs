//! Bulk single-pass checkpoint collection invariants:
//! - Exact retire-set equivalence on a wide shared DAG (> 512-slot BlockCache)
//!   with pinned roots and concurrent writes inside the checkpoint publish window.
//! - Every popped edge still validates `(live, generation)` even when the target
//!   slot was already visited via an earlier edge.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use worth_store::{Durability, Error, MediaOp, PageRef, RamDisk, RamMedia, Store};

use crate::{config, open_ram, Landing, ScriptedMedia};

#[test]
fn wide_shared_dag_checkpoint_retires_exact_unreachable_set_with_pins_and_concurrent_writes() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(71));

    // Build 1,200 leaves (> 2x the 512-slot BlockCache): 600 shared, 600 exclusive to old root.
    let shared: Vec<PageRef> = (0..600u32)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let exclusive: Vec<PageRef> = (600..1200u32)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let mut old_children = shared.clone();
    old_children.extend_from_slice(&exclusive);
    let old_root = store.pages().write(b"old-root", &old_children).unwrap();
    drop(store.commit(b"v1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[old_root], store.last_lsn()).unwrap();
    drop(store);

    // Reopen cold with a hook that writes a concurrent page during manifest replace.
    let armed = Arc::new(AtomicBool::new(false));
    let concurrent_page: Arc<Mutex<Option<PageRef>>> = Arc::new(Mutex::new(None));
    let store_slot: Arc<Mutex<Option<Arc<Store>>>> = Arc::new(Mutex::new(None));
    let shared_anchor = shared[0];
    let hook_armed = Arc::clone(&armed);
    let hook_page = Arc::clone(&concurrent_page);
    let hook_store = Arc::clone(&store_slot);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if hook_armed.load(Ordering::SeqCst)
            && at == Landing::Before
            && op == MediaOp::AtomicReplace
            && name == "manifest"
            && hook_armed.swap(false, Ordering::SeqCst)
            && let Some(s) = hook_store.lock().unwrap().as_ref()
        {
            let p = s.pages().write(b"concurrent-window", &[shared_anchor])?;
            *hook_page.lock().unwrap() = Some(p);
        }
        Ok(())
    });

    let (store, recovery) = Store::open(media, config(71)).unwrap();
    let store = Arc::new(store);
    *store_slot.lock().unwrap() = Some(Arc::clone(&store));
    assert_eq!(recovery.roots(), &[old_root]);

    // Pin old_root and run explicit reclamation: pinned old_root must keep
    // itself and all 600 exclusive leaves alive across `reclaim_pages`.
    let pin = store.pages().pin_root(old_root).unwrap();
    let new_root = store.pages().write(b"new-root", &shared).unwrap();
    drop(store.commit(b"v2", Durability::StrictFullSync, ()).unwrap());
    armed.store(true, Ordering::SeqCst);
    let r1 = store.reclaim_pages(&[new_root], store.last_lsn()).unwrap();
    assert_eq!(
        r1.retired_pages, 0,
        "pinned old_root keeps exclusive leaves alive across reclaim_pages"
    );
    let concurrent = concurrent_page
        .lock()
        .unwrap()
        .expect("concurrent write ran during publish window");
    assert_eq!(
        &*store.pages().read(concurrent).unwrap(),
        b"concurrent-window"
    );
    *store_slot.lock().unwrap() = None;

    // Drop pin and run explicit page reclamation with both new_root and concurrent page.
    drop(pin);
    drop(store.commit(b"v3", Durability::StrictFullSync, ()).unwrap());
    let r2 = store
        .reclaim_pages(&[new_root, concurrent], store.last_lsn())
        .unwrap();
    assert_eq!(
        r2.retired_pages, 601,
        "old_root + 600 exclusive leaves must all retire once unpinned"
    );

    // All shared leaves and the concurrent page remain live; retired leaves fail closed.
    for (i, &leaf) in shared.iter().enumerate() {
        assert_eq!(
            &*store.pages().read(leaf).unwrap(),
            &(i as u32).to_le_bytes()
        );
    }
    assert_eq!(
        &*store.pages().read(concurrent).unwrap(),
        b"concurrent-window"
    );
    assert!(matches!(
        store.pages().read(old_root),
        Err(Error::PageMissing { .. } | Error::StaleGeneration { .. })
    ));
    assert!(matches!(
        store.pages().read(exclusive[0]),
        Err(Error::PageMissing { .. } | Error::StaleGeneration { .. })
    ));
}

#[test]
fn checkpoint_rejects_stale_generation_on_duplicate_edge_to_visited_slot() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(72));
    let leaf = store.pages().write(b"leaf", &[]).unwrap();
    let root = store.pages().write(b"root", &[leaf]).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();

    // Pass both the live root and a stale-generation PageRef for the same slot.
    let stale_leaf = PageRef::from_bytes({
        let mut b = leaf.to_bytes();
        let bad_gen = leaf.generation() + 99;
        b[8..16].copy_from_slice(&bad_gen.to_le_bytes());
        b
    });
    // Pass `[stale_leaf, root]` to `reclaim_pages` so the LIFO DFS in
    // `collection::reachable` pops `root` first, visits and marks `leaf.slot()`
    // in `SlotBits`, and only then pops `stale_leaf` to prove `(live, generation)`
    // is still validated on already-visited slots.
    let reclaim_err = store
        .reclaim_pages(&[stale_leaf, root], store.last_lsn())
        .unwrap_err();
    assert!(
        matches!(reclaim_err, Error::StaleGeneration { slot, .. } if slot == leaf.slot()),
        "reclaim_pages duplicate edge with wrong generation must fail closed, got {reclaim_err:?}"
    );
    let ckpt_err = store
        .checkpoint(&[stale_leaf, root], store.last_lsn())
        .unwrap_err();
    assert!(
        matches!(ckpt_err, Error::StaleGeneration { slot, .. } if slot == leaf.slot()),
        "checkpoint duplicate edge with wrong generation must fail closed, got {ckpt_err:?}"
    );
}
