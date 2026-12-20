//! Adversarial crash-recovery, RootPin retention, concurrent write, and
//! CRC corruption proofs for `WRSTPIX2` lazy indexing and `slots.dat` tail truncation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use worth_store::{Durability, Error, Media, MediaOp, PageRef, RamDisk, RamMedia, Store};

use crate::{config, open_ram, Landing, ScriptedMedia};

fn slots_len(disk: &RamDisk) -> u64 {
    RamMedia::new(disk)
        .stat("pages/slots.dat")
        .unwrap()
        .unwrap_or(0)
}

fn find_index(disk: &RamDisk) -> String {
    let base = RamMedia::new(disk)
        .list("pages")
        .unwrap()
        .into_iter()
        .find(|n| n.starts_with("index-"))
        .expect("published index");
    format!("pages/{base}")
}

#[test]
fn crash_around_slots_truncation_recovers_and_preserves_generation_monotonicity() {
    for (label, stop_op, match_name) in [
        (
            "before_manifest",
            MediaOp::AtomicReplace,
            "manifest" as &str,
        ),
        ("before_truncate", MediaOp::Truncate, "pages/slots.dat"),
        ("before_old_index_remove", MediaOp::Remove, "pages/index-"),
    ] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(11));
        let old: Vec<PageRef> = (0..64)
            .map(|i| store.pages().write(&[i as u8; 2048], &[]).unwrap())
            .collect();
        let root_a = store.pages().write(b"root-a", &old).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root_a], store.last_lsn()).unwrap();
        let root_b = store.pages().write(b"root-b", &[]).unwrap();
        drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root_b], store.last_lsn()).unwrap();
        drop(store);

        // Next checkpoint moves root to slot 0 and attempts to truncate slots 1..=65.
        let armed = Arc::new(AtomicBool::new(false));
        let scripted = if stop_op == MediaOp::Truncate {
            ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(
                MediaOp::Truncate,
                |n| n == "pages/slots.dat",
                1,
                None,
            )
        } else {
            let arm_hook = Arc::clone(&armed);
            ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
                if arm_hook.load(Ordering::SeqCst)
                    && at == Landing::Before
                    && op == stop_op
                    && name.starts_with(match_name)
                {
                    return Err(Error::Crashed);
                }
                Ok(())
            })
        };
        let (store, _) = Store::open(scripted, config(11)).unwrap();
        let root_c = store.pages().write(b"root-c", &[]).unwrap();
        assert_eq!(root_c.slot(), 0, "{label}: reused slot 0");
        drop(store.commit(b"c3", Durability::StrictFullSync, ()).unwrap());
        armed.store(true, Ordering::SeqCst);
        let err = store.checkpoint(&[root_c], store.last_lsn()).unwrap_err();
        assert!(matches!(err, Error::Crashed), "{label}: {err:?}");
        drop(store);

        // Recover cleanly; either previous root_b or new root_c is published.
        let (recovered, rec) = open_ram(&disk, config(11));
        assert_eq!(rec.roots().len(), 1, "{label}");
        let live_root = rec.roots()[0];
        let body = recovered.pages().read(live_root).unwrap();
        if label == "before_manifest" {
            assert_eq!(&*body, b"root-b", "{label}");
        } else {
            assert_eq!(&*body, b"root-c", "{label}");
            // Even when crashed before truncate, min_new_generation prevents ABA!
            let fresh = recovered.pages().write(b"after-crash", &[]).unwrap();
            assert_eq!(fresh.slot(), 1, "{label}");
            assert!(
                fresh.generation() > old[1].generation(),
                "{label}: stale generation reuse"
            );
            assert!(matches!(
                recovered.pages().read(old[1]),
                Err(Error::StaleGeneration { .. })
            ));
            // Following checkpoint completes physical truncation cleanly.
            let final_root = recovered.pages().write(b"final", &[fresh]).unwrap();
            drop(
                recovered
                    .commit(b"c4", Durability::StrictFullSync, ())
                    .unwrap(),
            );
            recovered
                .checkpoint(&[final_root], recovered.last_lsn())
                .unwrap();
            assert!(
                slots_len(&disk) <= 3 * 4096,
                "{label}: slots.dat did not shrink after recovery ({})",
                slots_len(&disk)
            );
        }
    }
}

#[test]
fn pinned_old_root_protects_tail_pages_until_drop_then_next_checkpoint_truncates() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(12));
    let pages: Vec<PageRef> = (0..128)
        .map(|i| store.pages().write(&[i as u8; 2048], &[]).unwrap())
        .collect();
    let old_root = store.pages().write(b"old", &pages).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[old_root], store.last_lsn()).unwrap();
    let full_size = slots_len(&disk);
    assert!(full_size > 128 * 4096);

    // Hold a RootPin on old_root while replacing the manifest root.
    let pin = store.pages().pin_root(old_root).unwrap();
    let new_root = store.pages().write(b"new", &[]).unwrap();
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    let receipt = store.checkpoint(&[new_root], store.last_lsn()).unwrap();
    assert_eq!(receipt.retired_pages, 0, "pinned tail must not retire");
    assert_eq!(
        &*store.pages().read(pages[127]).unwrap(),
        &[127u8; 2048],
        "pinned page stays readable"
    );

    // Drop the pin -> next checkpoints retire old_root + 128 leaves and truncate tail.
    drop(pin);
    let r2 = store.checkpoint(&[new_root], store.last_lsn()).unwrap();
    assert_eq!(r2.retired_pages, 129);
    // Move root into reused slot 0 so slots 1..=129 trim away.
    let compact = store.pages().write(b"compact", &[]).unwrap();
    assert_eq!(compact.slot(), 0);
    drop(store.commit(b"c3", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[compact], store.last_lsn()).unwrap();
    assert_eq!(slots_len(&disk), 4096);
    assert_eq!(&*store.pages().read(compact).unwrap(), b"compact");
}

#[test]
fn concurrent_page_write_during_checkpoint_publication_is_not_truncated_or_lost() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(13));
    let tail: Vec<PageRef> = (0..32)
        .map(|i| store.pages().write(&[i as u8; 1024], &[]).unwrap())
        .collect();
    let root1 = store.pages().write(b"r1", &tail).unwrap();
    drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
    store.checkpoint(&[root1], store.last_lsn()).unwrap();
    drop(store);

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let index_landed = Arc::new(AtomicBool::new(false));
    let fired = Arc::new(AtomicBool::new(false));
    let (e_hook, r_hook, i_hook, f_hook) = (
        Arc::clone(&entered),
        Arc::clone(&release),
        Arc::clone(&index_landed),
        Arc::clone(&fired),
    );
    let scripted = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if op == MediaOp::AtomicReplace && name.starts_with("pages/index-") && at == Landing::After
        {
            i_hook.store(true, Ordering::SeqCst);
        }
        if op == MediaOp::AtomicReplace
            && name == "manifest"
            && at == Landing::Before
            && i_hook.load(Ordering::SeqCst)
            && !f_hook.swap(true, Ordering::SeqCst)
        {
            e_hook.wait();
            r_hook.wait();
        }
        Ok(())
    });
    let (store, _) = Store::open(scripted, config(13)).unwrap();
    let store = Arc::new(store);
    let ckpt_store = Arc::clone(&store);
    let handle = std::thread::spawn(move || ckpt_store.checkpoint(&[], ckpt_store.last_lsn()));

    entered.wait();
    // Concurrent writer allocates while checkpoint's index trimmed slots 0..=32.
    let concurrent = store.pages().write(b"concurrent-page", &[]).unwrap();
    release.wait();
    handle.join().unwrap().unwrap();

    // Concurrent page must remain readable AND an immediate allocation right after
    // concurrent-tail retention (without an intervening checkpoint) must reuse a
    // trimmed slot at strictly higher generation rather than returning Corrupt.
    assert_eq!(
        &*store.pages().read(concurrent).unwrap(),
        b"concurrent-page"
    );
    let immediate = store
        .pages()
        .write(b"immediate-after-tail-retention", &[])
        .expect("immediate write after concurrent tail retention must succeed");
    assert_eq!(immediate.slot(), 0, "must reuse trimmed slot 0");
    assert!(
        immediate.generation() > tail[0].generation(),
        "reused trimmed slot must strictly advance generation"
    );
    assert_eq!(
        &*store.pages().read(immediate).unwrap(),
        b"immediate-after-tail-retention"
    );
    drop(store.commit(b"c2", Durability::StrictFullSync, ()).unwrap());
    store
        .checkpoint(&[concurrent, immediate], store.last_lsn())
        .unwrap();
    drop(store);

    let (reopened, rec) = open_ram(&disk, config(13));
    assert_eq!(rec.roots(), &[concurrent, immediate]);
    assert_eq!(
        &*reopened.pages().read(concurrent).unwrap(),
        b"concurrent-page"
    );
    assert_eq!(
        &*reopened.pages().read(immediate).unwrap(),
        b"immediate-after-tail-retention"
    );
}

#[test]
fn wrstpix2_crc_rejects_corruption_in_header_roots_directory_and_children() {
    let build = || {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(14));
        let leaf = store.pages().write(b"leaf-payload", &[]).unwrap();
        let mid = store.pages().write(b"mid-payload", &[leaf]).unwrap();
        let root = store.pages().write(b"root-payload", &[mid]).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root], store.last_lsn()).unwrap();
        drop(store);
        (disk, root, mid, leaf)
    };

    // 1. Corrupt header byte -> open must reject with Corrupt.
    {
        let (disk, ..) = build();
        let idx = find_index(&disk);
        let mut raw = RamMedia::new(&disk)
            .read_range(
                &idx,
                0,
                RamMedia::new(&disk).stat(&idx).unwrap().unwrap() as usize,
            )
            .unwrap();
        raw[10] ^= 0xff;
        RamMedia::new(&disk).atomic_replace(&idx, &raw).unwrap();
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(14)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 2. Corrupt inline roots byte -> open must reject with Corrupt.
    {
        let (disk, ..) = build();
        let idx = find_index(&disk);
        let mut raw = RamMedia::new(&disk)
            .read_range(
                &idx,
                0,
                RamMedia::new(&disk).stat(&idx).unwrap().unwrap() as usize,
            )
            .unwrap();
        raw[62] ^= 0xff;
        RamMedia::new(&disk).atomic_replace(&idx, &raw).unwrap();
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(14)),
            Err(Error::Corrupt { .. })
        ));
    }

    // 3. Corrupt block 0 (inside 4 KiB open prefix) -> open rejects; corrupt block 25
    //    (past 4 KiB open prefix) -> lazy read rejects with Corrupt.
    {
        let (disk, ..) = build();
        let idx = find_index(&disk);
        let len = RamMedia::new(&disk).stat(&idx).unwrap().unwrap() as usize;
        let mut raw = RamMedia::new(&disk).read_range(&idx, 0, len).unwrap();
        let roots_bytes = u32::from_le_bytes(raw[36..40].try_into().unwrap()) as usize;
        raw[60 + roots_bytes + 4] ^= 0xff;
        RamMedia::new(&disk).atomic_replace(&idx, &raw).unwrap();
        assert!(matches!(
            Store::open(RamMedia::new(&disk), config(14)),
            Err(Error::Corrupt { .. })
        ));
    }
    {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(15));
        let leaves: Vec<PageRef> = (0..220)
            .map(|i| store.pages().write(&[i as u8; 32], &[]).unwrap())
            .collect();
        let root = store.pages().write(b"big-root", &leaves).unwrap();
        drop(store.commit(b"c1", Durability::StrictFullSync, ()).unwrap());
        store.checkpoint(&[root], store.last_lsn()).unwrap();
        drop(store);
        let idx = find_index(&disk);
        let len = RamMedia::new(&disk).stat(&idx).unwrap().unwrap() as usize;
        let mut raw = RamMedia::new(&disk).read_range(&idx, 0, len).unwrap();
        let roots_bytes = u32::from_le_bytes(raw[36..40].try_into().unwrap()) as usize;
        raw[60 + roots_bytes + 25 * (8 * 24 + 4) + 4] ^= 0xff;
        RamMedia::new(&disk).atomic_replace(&idx, &raw).unwrap();
        let (store, _) = open_ram(&disk, config(15));
        assert!(matches!(
            store.pages().read(leaves[200]),
            Err(Error::Corrupt { .. })
        ));
    }

    // 4. Corrupt `mid`'s children section byte -> lazy children read rejects with Corrupt.
    {
        let (disk, _root, mid, _leaf) = build();
        let idx = find_index(&disk);
        let mut raw = RamMedia::new(&disk)
            .read_range(
                &idx,
                0,
                RamMedia::new(&disk).stat(&idx).unwrap().unwrap() as usize,
            )
            .unwrap();
        let children_bytes = u64::from_le_bytes(raw[40..48].try_into().unwrap()) as usize;
        let mid_child_byte = raw.len() - children_bytes;
        raw[mid_child_byte] ^= 0xff;
        RamMedia::new(&disk).atomic_replace(&idx, &raw).unwrap();
        let (store, _) = open_ram(&disk, config(14));
        assert!(matches!(
            store.pages().children(mid),
            Err(Error::Corrupt { .. })
        ));
    }
}
