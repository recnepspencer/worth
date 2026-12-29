//! The sharded CLOCK frame cache: bounded probes, generations, sharing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_store::{
    Durability, Error, MediaOp, PageRef, RamDisk, RamMedia, SharedCachePool, StorageBudgetEnvelope,
    Store,
};

use crate::{config, home, open_ram, Landing, ScriptedMedia};

/// 64 KiB of frames: 16 KiB per shard.
fn tight() -> StorageBudgetEnvelope {
    StorageBudgetEnvelope::new(64 << 10, 32 << 10, 16 << 10, 64 << 10).unwrap()
}

#[test]
fn a_shard_full_of_pinned_frames_refuses_within_two_clock_laps() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(tight()));
    let pages = store.pages();
    let target = |page: PageRef| pages.cache_pool().shard_of(home(1), page.slot()) == 0;
    let mut pins = Vec::new();
    let refusal = loop {
        let page = match pages.write(&[pins.len() as u8; 300], &[]) {
            Ok(page) => page,
            Err(error) => break error,
        };
        if target(page) {
            match pages.pin_frame(page) {
                Ok(pin) => pins.push(pin),
                Err(error) => break error,
            }
        }
        assert!(
            pins.len() < 64,
            "a 16 KiB shard cannot hold 64 frames of 300 bytes"
        );
    };
    let stats = pages.cache_pool().stats();
    let Error::CacheSaturated { shard, probes } = refusal else {
        panic!("unexpected refusal: {refusal}")
    };
    assert_eq!(shard, 0);
    assert!(
        probes <= 2 * stats.max_shard_frames,
        "{probes} probes over {} frames",
        stats.max_shard_frames
    );
    assert!(stats.max_probes <= 2 * stats.max_shard_frames);
    assert!(stats.saturations >= 1 && pins.len() >= 10);
    drop(pins);
    pages
        .write(b"room again", &[])
        .expect("unpinning frees the shard");
}

#[test]
fn a_reference_to_a_reclaimed_slot_is_refused_after_the_slot_is_reused() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let pages = store.pages();
    let old = pages.write(b"old page", &[]).unwrap();
    store.reclaim_pages(&[], store.last_lsn()).unwrap();
    let new = pages.write(b"new page", &[]).unwrap();
    assert_eq!(new.slot(), old.slot(), "the retired slot was reused");
    assert!(new.generation() > old.generation());
    let refused = pages.read(old);
    assert!(
        matches!(refused, Err(Error::StaleGeneration { presented, current, .. })
            if presented == old.generation() && current == new.generation()),
        "{refused:?}"
    );
    assert_eq!(&*pages.read(new).unwrap(), b"new page");
    let forged = PageRef::from_bytes({
        let mut bytes = new.to_bytes();
        bytes[8] += 1;
        bytes
    });
    assert!(
        pages.read(forged).is_err(),
        "a generation from the future is refused too"
    );
}

#[test]
fn stores_sharing_one_pool_never_read_each_others_frames() {
    let pool = SharedCachePool::new(StorageBudgetEnvelope::default());
    let (disk_a, disk_b) = (RamDisk::new(), RamDisk::new());
    let (a, _) = open_ram(&disk_a, config(1).with_cache_pool(pool.clone()));
    let (b, _) = open_ram(&disk_b, config(2).with_cache_pool(pool.clone()));
    let page_a = a.pages().write(b"from a", &[]).unwrap();
    let page_b = b.pages().write(b"from b", &[]).unwrap();
    assert_eq!(page_a, page_b, "both homes allocate the same first slot");
    assert_eq!(&*a.pages().read(page_a).unwrap(), b"from a");
    assert_eq!(&*b.pages().read(page_b).unwrap(), b"from b");
    assert_eq!(pool.stats().frames, 2);
    assert_eq!(pool.shard_count(), 16);
}

#[test]
fn clean_frames_are_evicted_to_stay_within_the_envelope_and_page_back_in() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(tight()));
    let pages: Vec<PageRef> = (0..200_u32)
        .map(|n| {
            store
                .pages()
                .write(&n.to_le_bytes().repeat(250), &[])
                .unwrap()
        })
        .collect();
    let root = store.pages().write(b"root", &pages[..50]).unwrap();
    let _ = store
        .commit(b"tree", Durability::StrictFullSync, ())
        .unwrap();
    store.reclaim_pages(&[root], store.last_lsn()).unwrap();
    let stats = store.pages().cache_pool().stats();
    assert!(
        stats.resident_bytes <= tight().cache_bytes(),
        "{} resident",
        stats.resident_bytes
    );
    assert!(stats.evictions > 0);
    let before = store.media_counters();
    for (n, page) in pages[..50].iter().enumerate() {
        assert_eq!(
            &*store.pages().read(*page).unwrap(),
            (n as u32).to_le_bytes().repeat(250).as_slice()
        );
    }
    assert!(
        store.media_counters().since(&before).reads > 0,
        "evicted pages paged back in from the media"
    );
    assert!(
        store.pages().read(pages[60]).is_err(),
        "pages outside the checkpointed roots were retired"
    );
}

#[test]
fn inconsistent_budget_envelopes_are_refused() {
    assert!(matches!(
        StorageBudgetEnvelope::new(4096, 0, 0, 0),
        Err(Error::InvalidConfig { .. })
    ));
    assert!(matches!(
        StorageBudgetEnvelope::new(64 << 10, 48 << 10, 32 << 10, 0),
        Err(Error::InvalidConfig { .. })
    ));
}

/// A frame pin outlives its page: a checkpoint retires the page, its slot
/// is reused at a newer generation, then the old pin drops. Retirement
/// returns the pinned bytes, and the late drop releases nothing (it must
/// not touch the newer frame in the same slot).
#[test]
fn a_frame_pin_dropped_after_its_slot_was_reused_releases_nothing_twice() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let pages = store.pages();
    let old = pages.write(&[1; 1000], &[]).unwrap();
    store.checkpoint(&[old], store.last_lsn()).unwrap();
    let pin = pages.pin_frame(old).unwrap();
    assert_eq!(pages.cache_pool().stats().pinned_bytes, 1000);

    let other = pages.write(&[2; 500], &[]).unwrap();
    store.reclaim_pages(&[other], store.last_lsn()).unwrap();
    assert_eq!(
        pages.cache_pool().stats().pinned_bytes,
        0,
        "retiring the page unpinned it"
    );
    let newer = pages.write(&[3; 1000], &[]).unwrap();
    assert_eq!(
        (newer.slot(), newer.generation()),
        (old.slot(), old.generation() + 1),
        "the retired slot was reused"
    );
    drop(pin);
    assert_eq!(pages.cache_pool().stats().pinned_bytes, 0);
    let again = pages.pin_frame(newer).unwrap();
    assert_eq!(pages.cache_pool().stats().pinned_bytes, 1000);
    drop(again);
    assert_eq!(pages.cache_pool().stats().pinned_bytes, 0);
    assert_eq!(&*pages.read(newer).unwrap(), &[3; 1000]);
}

/// Only a frame's first pin is charged, so pinning an already pinned frame
/// fits even when the pinned budget is exactly full.
#[test]
fn a_second_pin_of_a_frame_fits_an_exactly_full_pinned_budget() {
    let envelope = StorageBudgetEnvelope::new(1 << 20, 1000, 64 << 10, 64 << 10).unwrap();
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(envelope));
    let page = store.pages().write(&[4; 1000], &[]).unwrap();
    let first = store.pages().pin_frame(page).unwrap();
    let second = store.pages().pin_frame(page).unwrap();
    assert_eq!(store.pages().cache_pool().stats().pinned_bytes, 1000);
    drop(first);
    assert_eq!(store.pages().cache_pool().stats().pinned_bytes, 1000);
    drop(second);
    assert_eq!(store.pages().cache_pool().stats().pinned_bytes, 0);
}

/// A write that fills a shard with dirty frames, then fails to write them
/// back, admits no frame of its own, and the failure fuses the store: it
/// refuses until a reopen, after which writes and checkpoints go on.
#[test]
fn a_write_whose_saturated_write_back_fails_admits_nothing_and_fuses_the_store() {
    let disk = RamDisk::new();
    let failing = Arc::new(AtomicBool::new(false));
    let armed = failing.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, landing| {
        if op == MediaOp::Write
            && name == "pages/slots.dat"
            && landing == Landing::Before
            && armed.load(Ordering::SeqCst)
        {
            return Err(Error::Crashed);
        }
        Ok(())
    });
    let roomy_dirty = StorageBudgetEnvelope::new(64 << 10, 0, 64 << 10, 64 << 10).unwrap();
    let (store, _) = Store::open(media, config(1).with_envelope(roomy_dirty)).unwrap();
    let pages = store.pages();
    failing.store(true, Ordering::SeqCst);
    let mut written = Vec::new();
    let refused = loop {
        match pages.write(&[written.len() as u8; 3000], &[]) {
            Ok(page) => written.push(page),
            Err(error) => break error,
        }
        assert!(written.len() <= 20, "five frames fill a 16 KiB shard");
    };
    assert!(matches!(refused, Error::Crashed), "{refused:?}");
    assert_eq!(
        pages.cache_pool().stats().frames,
        written.len(),
        "the refused write left no frame behind"
    );
    failing.store(false, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&written, store.last_lsn()),
        Err(Error::Crashed)
    ));
    drop(store);
    let (store, _) = open_ram(&disk, config(1).with_envelope(roomy_dirty));
    let later = store.pages().write(&[0xee; 3000], &[]).unwrap();
    store.checkpoint(&[later], store.last_lsn()).unwrap();
    assert_eq!(&*store.pages().read(later).unwrap(), &[0xee; 3000]);
}

/// Regression for `WORTH_DST_SEED=143 cargo test --release -p dst-court
/// relational_home_dst` (its checkpoint refusal): an open that crashed with
/// an unwritten frame left it dirty in the shared pool, held for good, and
/// the reopened home could no longer admit a frame into that shard.
#[test]
fn a_reopened_home_reclaims_the_frames_its_crashed_open_left_dirty() {
    let pool =
        SharedCachePool::new(StorageBudgetEnvelope::new(64 << 10, 0, 60 << 10, 64 << 10).unwrap());
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_cache_pool(pool.clone()));
    let shard = |page: PageRef| pool.shard_of(home(1), page.slot());
    let mut shards = Vec::new();
    let lost = loop {
        let page = store.pages().write(&[7; 3000], &[]).unwrap();
        if shards.iter().filter(|&&id| id == shard(page)).count() == 4 {
            break page;
        }
        shards.push(shard(page));
    };
    assert!(
        pool.stats().dirty_bytes > 0,
        "the last frame is still unwritten"
    );
    drop(store);
    disk.crash();
    let (store, _) = open_ram(&disk, config(1).with_cache_pool(pool.clone()));
    while store
        .pages()
        .write(&[9; 3000], &[])
        .expect("the crashed open's frames hold nothing")
        .slot()
        < lost.slot()
    {}
    assert!(pool.stats().resident_bytes <= pool.envelope().cache_bytes());
}

#[test]
fn last_cache_selection_binds_frames_and_wal_spill_together() {
    let private = StorageBudgetEnvelope::new(1 << 20, 0, 64 << 10, 0).unwrap();
    let pool = SharedCachePool::new(StorageBudgetEnvelope::default());
    for shared in [false, true] {
        let cfg = if shared {
            config(1)
                .with_envelope(private)
                .with_cache_pool(pool.clone())
        } else {
            config(1)
                .with_cache_pool(pool.clone())
                .with_envelope(private)
        };
        let (store, _) = open_ram(&RamDisk::new(), cfg);
        store.pages().write(b"one", &[]).unwrap();
        assert_eq!(pool.stats().frames, usize::from(shared));
        let before = store.media_counters();
        drop(
            store
                .commit(b"pending", Durability::MemoryOnly, ())
                .unwrap(),
        );
        assert_eq!(
            store.media_counters().since(&before).writes,
            u64::from(!shared)
        );
    }
}

#[test]
fn index_blocks_and_child_lists_scale_with_the_open_envelope() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let child = store.pages().write(b"child", &[]).unwrap();
    let parent = store.pages().write(b"parent", &[child; 129]).unwrap();
    let mut other = parent;
    for _ in 0..128 {
        other = store.pages().write(b"next group", &[]).unwrap();
    }
    let root = store.pages().write(b"root", &[parent, other]).unwrap();
    store.checkpoint(&[root], store.last_lsn()).unwrap();
    drop(store);

    for (budget, misses) in [(tight(), true), (StorageBudgetEnvelope::default(), false)] {
        let (store, _) = open_ram(&disk, config(1).with_envelope(budget));
        let pages = store.pages();
        assert_eq!(pages.children(parent).unwrap(), [child; 129]);
        let before = store.media_counters();
        assert_eq!(pages.children(parent).unwrap(), [child; 129]);
        assert_eq!(store.media_counters().since(&before).reads > 0, misses);
        assert!(pages.children(other).unwrap().is_empty());
        let before = store.media_counters();
        assert!(pages.children(child).unwrap().is_empty());
        assert_eq!(store.media_counters().since(&before).reads > 0, misses);
    }
}
