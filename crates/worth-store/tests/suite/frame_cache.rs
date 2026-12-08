//! The sharded CLOCK frame cache: bounded probes, generations, sharing.

use worth_store::{
    Durability, Error, PageRef, RamDisk, SharedCachePool, StorageBudgetEnvelope, CACHE_SHARDS,
};

use crate::{config, home, open_ram};

/// 64 KiB of frames: 4 KiB per shard.
fn tight() -> StorageBudgetEnvelope {
    StorageBudgetEnvelope::new(64 << 10, 32 << 10, 16 << 10, 64 << 10).unwrap()
}

#[test]
fn a_shard_full_of_pinned_frames_refuses_within_two_clock_laps() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(tight()));
    let pages = store.pages();
    let target = |page: PageRef| pages.cache_pool().shard_of(home(1), page) == 0;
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
            "a 4 KiB shard cannot hold 64 frames of 300 bytes"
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
    store.checkpoint(&[], store.last_lsn()).unwrap();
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
    assert_eq!(CACHE_SHARDS, 16);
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
    store.checkpoint(&[root], store.last_lsn()).unwrap();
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
