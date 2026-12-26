//! Concurrency and tail-truncation invariants for copy-on-write 4 KiB page
//! indexes: off-lock >16-group cold writes, off-lock free-slot refills,
//! deferred arena unlinking across in-flight cold reads, and truncation fencing
//! against concurrent dirty writeback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use worth_store::{Durability, Media, MediaOp, RamDisk, RamMedia, StorageBudgetEnvelope, Store};

use crate::{config, open_ram, Landing, ScriptedMedia};

#[test]
fn cold_write_across_more_than_sixteen_leaf_groups_and_free_refill_succeed_off_lock() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(87));
    // Populate 20 distinct 128-slot leaf groups (> 16-entry BlockCache capacity).
    let mut representatives = Vec::new();
    let mut disposable = Vec::new();
    for g in 0..20u32 {
        let mut group_pages = Vec::new();
        for i in 0..128u32 {
            let p = store
                .pages()
                .write(&(g * 1000 + i).to_le_bytes(), &[])
                .unwrap();
            group_pages.push(p);
        }
        representatives.push(group_pages[0]);
        disposable.extend_from_slice(&group_pages[1..10]);
    }
    let keep_root = store.pages().write(b"keep", &representatives).unwrap();
    let drop_root = store.pages().write(b"drop", &disposable).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store
        .checkpoint(&[keep_root, drop_root], store.last_lsn())
        .unwrap();
    // Reclaim 180 disposable pages (> 64 inline free hints) so cold reopen must
    // run off-lock free-slot refill and verification.
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    store.reclaim_pages(&[keep_root], store.last_lsn()).unwrap();
    drop(store);

    // Park a cold `pages/blocks-` read during >16-group validation (and again
    // during free-slot refill) while verifying a hot cache-hit reader proceeds
    // concurrently without blocking on the page mutex.
    let armed = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let hook_armed = Arc::clone(&armed);
    let b_in = Arc::clone(&entered);
    let b_out = Arc::clone(&release);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::Read
            && name.starts_with("pages/blocks-")
            && hook_armed.swap(false, Ordering::SeqCst)
        {
            b_in.wait();
            b_out.wait();
        }
        Ok(())
    });
    let (reopened, _) = Store::open(media, config(87)).unwrap();
    let reopened = Arc::new(reopened);
    // Warm `keep_root` into the frame cache and its leaf block into BlockCache.
    assert_eq!(&*reopened.pages().read(keep_root).unwrap(), b"keep");

    // 1. Park cold >16-group child validation off-lock; hot reader must progress.
    armed.store(true, Ordering::SeqCst);
    let writer_store = Arc::clone(&reopened);
    let reps_clone = representatives.clone();
    let writer = std::thread::spawn(move || writer_store.pages().write(b"wide", &reps_clone));
    entered.wait();
    for _ in 0..64 {
        assert_eq!(&*reopened.pages().read(keep_root).unwrap(), b"keep");
    }
    release.wait();
    let wide = writer.join().unwrap().unwrap();

    // 2. Drain inline free hints (64), then park off-lock free-slot refill read.
    let mut extras = vec![wide];
    for i in 0..63u32 {
        extras.push(reopened.pages().write(&i.to_le_bytes(), &[]).unwrap());
    }
    armed.store(true, Ordering::SeqCst);
    let refill_store = Arc::clone(&reopened);
    let refiller = std::thread::spawn(move || {
        let mut more = Vec::new();
        for i in 63..80u32 {
            more.push(refill_store.pages().write(&i.to_le_bytes(), &[]).unwrap());
        }
        more
    });
    entered.wait();
    for _ in 0..64 {
        assert_eq!(&*reopened.pages().read(keep_root).unwrap(), b"keep");
    }
    release.wait();
    extras.extend(refiller.join().unwrap());

    let final_root = reopened.pages().write(b"final", &extras).unwrap();
    drop(
        reopened
            .commit(b"c3", Durability::StrictFullSync, ())
            .unwrap(),
    );
    reopened
        .checkpoint(&[keep_root, final_root], reopened.last_lsn())
        .unwrap();
    drop(reopened);

    let (check, _) = open_ram(&disk, config(87));
    assert_eq!(&*check.pages().read(wide).unwrap(), b"wide");
    assert_eq!(check.pages().children(wide).unwrap(), representatives);
}

#[test]
fn cold_read_rechecks_liveness_after_concurrent_reclamation_replaces_index() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(94));
    let fillers: Vec<_> = (0..128u32)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let survivor = store.pages().write(b"survivor", &[]).unwrap();
    let victim = store.pages().write(b"victim", &[]).unwrap();
    assert!(victim.slot() >= 128);
    let mut children = fillers;
    children.push(survivor);
    children.push(victim);
    let root = store.pages().write(b"root", &children).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // Park a cold read of `victim` right AFTER `pages/slots.dat` returns its bytes
    // and BEFORE `PagesInner::read` rechecks liveness and inserts into the cache.
    let armed = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let flag = Arc::clone(&armed);
    let b_in = Arc::clone(&entered);
    let b_out = Arc::clone(&release);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::After
            && op == MediaOp::Read
            && name == "pages/slots.dat"
            && flag.swap(false, Ordering::SeqCst)
        {
            b_in.wait();
            b_out.wait();
        }
        Ok(())
    });
    let (store, _) = Store::open(media, config(94)).unwrap();
    let store = Arc::new(store);

    armed.store(true, Ordering::SeqCst);
    let reader_store = Arc::clone(&store);
    let reader = std::thread::spawn(move || reader_store.pages().read(victim));
    entered.wait();

    // Reclaim `victim`, publishing a fresh index with an empty BlockCache.
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    let receipt = store.reclaim_pages(&[survivor], store.last_lsn()).unwrap();
    assert!(receipt.retired_pages >= 1);
    release.wait();

    let result = reader.join().unwrap();
    assert!(
        matches!(
            result,
            Err(worth_store::Error::PageMissing { .. } | worth_store::Error::StaleGeneration { .. })
        ),
        "cold read overtaken by reclamation must fail liveness recheck, got {result:?}"
    );
    assert!(store.pages().read(victim).is_err());
}

#[test]
fn cold_read_survives_concurrent_reclamation_unlinking_previous_arena() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(88));
    // Put `survivor` in leaf group 1 (slot >= 128) so pinning `root` (inline)
    // does not pre-warm leaf group 1 before the cold reader starts.
    let fillers: Vec<_> = (0..128u32)
        .map(|i| store.pages().write(&i.to_le_bytes(), &[]).unwrap())
        .collect();
    let survivor = store.pages().write(b"survivor", &[]).unwrap();
    assert!(survivor.slot() >= 128);
    let victim = store.pages().write(b"victim", &[]).unwrap();
    let mut children = fillers;
    children.push(survivor);
    children.push(victim);
    let root = store.pages().write(b"root", &children).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    // Park the first cold read on `pages/blocks-` while another thread runs
    // `reclaim_pages` (creating arena 2 and superseding arena 1).
    let parked = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let p_flag = Arc::clone(&parked);
    let b_in = Arc::clone(&entered);
    let b_out = Arc::clone(&release);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::Read
            && name.starts_with("pages/blocks-")
            && p_flag.swap(false, Ordering::SeqCst)
        {
            b_in.wait();
            b_out.wait();
        }
        Ok(())
    });
    let (store, _) = Store::open(media, config(88)).unwrap();
    let store = Arc::new(store);

    parked.store(true, Ordering::SeqCst);
    let reader_store = Arc::clone(&store);
    let handle = std::thread::spawn(move || reader_store.pages().read(survivor));

    entered.wait();
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    let receipt = store.reclaim_pages(&[survivor], store.last_lsn()).unwrap();
    assert!(receipt.retired_pages >= 1);
    release.wait();

    let bytes = handle.join().unwrap().unwrap();
    assert_eq!(&*bytes, b"survivor");
    let block_files: Vec<String> = RamMedia::new(&disk)
        .list("pages")
        .unwrap()
        .into_iter()
        .filter(|n| n.starts_with("blocks-"))
        .collect();
    assert_eq!(
        block_files.len(),
        1,
        "deferred old arena must unlink on reader drop: {block_files:?}"
    );
}

#[test]
fn reclaim_tail_truncation_fences_concurrent_writeback_from_losing_tail_bytes() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let in_truncate = Arc::new(Barrier::new(2));
    let release_truncate = Arc::new(Barrier::new(2));
    let flag = Arc::clone(&armed);
    let b_in = Arc::clone(&in_truncate);
    let b_out = Arc::clone(&release_truncate);
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::Truncate
            && name == "pages/slots.dat"
            && flag.swap(false, Ordering::SeqCst)
        {
            b_in.wait();
            b_out.wait();
        }
        Ok(())
    });
    let env = StorageBudgetEnvelope::new(256 << 10, 128 << 10, 32 << 10, 256 << 10).unwrap();
    let cfg = config(89).with_envelope(env);
    let (store, _) = Store::open(media, cfg.clone()).unwrap();
    let store = Arc::new(store);

    let keep = store.pages().write(b"keep-slot-0", &[]).unwrap();
    let mut tail = Vec::new();
    for i in 0..32u32 {
        tail.push(store.pages().write(&vec![i as u8; 4000], &[]).unwrap());
    }
    let tail_root = store.pages().write(b"tail-root", &tail).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store
        .checkpoint(&[keep, tail_root], store.last_lsn())
        .unwrap();
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());

    // Start `reclaim_pages` that trims the 33 tail slots; park inside `Truncate`
    // while a concurrent writer allocates + forces dirty writeback.
    armed.store(true, Ordering::SeqCst);
    let reclaim_store = Arc::clone(&store);
    let reclaimer = std::thread::spawn(move || {
        reclaim_store
            .reclaim_pages(&[keep], reclaim_store.last_lsn())
            .unwrap()
    });
    in_truncate.wait();

    let writer_store = Arc::clone(&store);
    let writer = std::thread::spawn(move || {
        let mut written = Vec::new();
        for i in 0..16u32 {
            let body = vec![0xD0u8.wrapping_add(i as u8); 4000];
            written.push((writer_store.pages().write(&body, &[]).unwrap(), body));
        }
        written
    });
    for _ in 0..64 {
        std::thread::yield_now();
    }
    release_truncate.wait();

    let receipt = reclaimer.join().unwrap();
    assert_eq!(receipt.retired_pages, 33);
    let written = writer.join().unwrap();
    let refs: Vec<_> = written.iter().map(|(p, _)| *p).collect();
    let new_root = store.pages().write(b"post-truncate", &refs).unwrap();
    drop(store.commit(b"c3", Durability::StrictFullSync, ()).unwrap());
    store
        .checkpoint(&[keep, new_root], store.last_lsn())
        .unwrap();
    drop(store);

    let (reopened, _) = open_ram(&disk, cfg);
    for (page, expected) in written {
        assert_eq!(&*reopened.pages().read(page).unwrap(), expected.as_slice());
    }
}
