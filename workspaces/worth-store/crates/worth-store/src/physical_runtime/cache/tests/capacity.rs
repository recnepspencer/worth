use worth_store_physical_format::{
    ExtentAllocationGeneration, RecordArtifactFile, RecordFrameCoordinate,
};

use super::{
    frame, load_byte, page, permit, permit_gate, same_shard_pages, PhysicalFrameCache, PAGE_BYTES,
};
use crate::physical_runtime::cache::{FrameCacheDenial, SHARD_COUNT};

#[test]
fn larger_budget_retains_the_same_working_set_that_evicts_at_a_small_budget() {
    let permit = permit(&permit_gate(1));
    let small = PhysicalFrameCache::new(256 * 1024);
    let large = PhysicalFrameCache::new(2 * 1024 * 1024);
    let working_set = 192;

    for cache in [&small, &large] {
        for index in 0..working_set {
            let guard = load_byte(cache, page(index), &permit, index as u8);
            assert_eq!(guard.bytes()[0], index as u8);
            let stats = cache.stats();
            assert!(stats.resident_bytes <= stats.capacity_bytes);
        }
    }

    for index in 0..working_set {
        let key = page(index);
        assert_eq!(
            large.pin(key, &permit).unwrap().unwrap().bytes()[0],
            index as u8
        );
    }
    assert_eq!(large.stats().hits, working_set as u64);
    assert_eq!(
        large.stats().resident_bytes,
        (PAGE_BYTES * working_set) as u64
    );
    assert_eq!(large.stats().evictions, 0);
    assert!(small.stats().evictions > 0);
    assert!(small.stats().resident_bytes <= 256 * 1024);
    assert_eq!(
        PhysicalFrameCache::new(256 * 1024 * 1024)
            .stats()
            .capacity_bytes,
        256 * 1024 * 1024
    );
}

#[test]
fn one_touch_scan_preserves_the_previously_hit_working_set_in_its_shard() {
    let cache = PhysicalFrameCache::new(8 * PAGE_BYTES);
    let permit = permit(&permit_gate(1));
    let mut keys = same_shard_pages();
    let hot: Vec<_> = keys.by_ref().take(4).collect();

    for (index, &key) in hot.iter().enumerate() {
        drop(load_byte(&cache, key, &permit, index as u8));
        assert!(cache.pin(key, &permit).unwrap().is_some());
    }
    for key in keys.take(128) {
        drop(load_byte(&cache, key, &permit, 0xff));
    }
    for (index, key) in hot.into_iter().enumerate() {
        assert_eq!(
            cache.pin(key, &permit).unwrap().unwrap().bytes()[0],
            index as u8
        );
    }
    assert!(cache.stats().evictions > 0);
}

#[test]
fn bytes_held_by_multiple_guards_are_counted_once_and_refused_until_last_drop() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES);
    let permit = permit(&permit_gate(1));
    let mut keys = same_shard_pages();
    let held_key = keys.next().unwrap();
    let incoming = keys.next().unwrap();
    let held = load_byte(&cache, held_key, &permit, 0x42);
    let duplicate = cache.pin(held_key, &permit).unwrap().unwrap();
    assert_eq!(held.bytes().as_ptr(), duplicate.bytes().as_ptr());
    assert_eq!(cache.stats().pinned_frames, 1);

    drop(held);
    assert!(matches!(
        cache.pin_or_load(incoming, &permit, |_| panic!(
            "pinned denial must precede the load"
        )),
        Err(FrameCacheDenial::CapacityPinned {
            capacity_bytes: PAGE_BYTES,
            pinned_bytes: PAGE_BYTES,
            requested_bytes: PAGE_BYTES,
        })
    ));
    assert_eq!(duplicate.bytes()[0], 0x42);
    assert_eq!(cache.stats().evictions, 0);

    drop(duplicate);
    assert_eq!(cache.stats().pinned_frames, 0);
    assert_eq!(load_byte(&cache, incoming, &permit, 0x21).bytes()[0], 0x21);
    assert!(cache.pin(held_key, &permit).unwrap().is_none());
}

#[test]
fn fixed_frames_reuse_the_same_buffer_and_share_capacity_with_variable_payloads() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES);
    let permit = permit(&permit_gate(1));
    let whole_file = super::FrameKey::new(
        RecordFrameCoordinate::new(RecordArtifactFile::RootManifest { generation: 1 }, 0, 1237)
            .unwrap(),
        ExtentAllocationGeneration::OPENED,
    );
    let shard = whole_file.address().shard_index();
    let mut keys = (0..)
        .map(page)
        .filter(|key| key.address().shard_index() == shard);
    let first = keys.next().unwrap();
    let second = keys.next().unwrap();

    let first_guard = load_byte(&cache, first, &permit, 0xf1);
    let buffer = first_guard.bytes().as_ptr();
    assert_eq!(buffer.addr() % PAGE_BYTES, 0);
    drop(first_guard);
    let second_guard = load_byte(&cache, second, &permit, 0xf2);
    assert_eq!(second_guard.bytes().as_ptr(), buffer);
    assert!(cache.shard(second.address()).lock().slab_reuses() > 0);
    drop(second_guard);

    let whole_file = load_byte(&cache, whole_file, &permit, 0xf3);
    assert_eq!(whole_file.bytes(), &[0xf3; 1237]);
    assert!(cache.pin(second, &permit).unwrap().is_none());
    assert_eq!(cache.stats().resident_bytes, 1237);
}

#[test]
fn oversized_payload_is_refused_before_loading_or_displacing_residents() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES);
    let permit = permit(&permit_gate(1));
    let resident = page(0);
    let oversized = frame(0, PAGE_BYTES + 1, ExtentAllocationGeneration::OPENED);
    drop(load_byte(&cache, resident, &permit, 1));

    assert!(matches!(
        cache.pin_or_load(oversized, &permit, |_| panic!("oversized load ran")),
        Err(FrameCacheDenial::ExceedsCapacity { capacity_bytes, requested_bytes })
            if capacity_bytes == PAGE_BYTES && requested_bytes == PAGE_BYTES + 1
    ));
    assert!(cache.pin(resident, &permit).unwrap().is_some());
    assert_eq!(cache.stats().evictions, 0);
}

#[test]
fn working_set_shift_evicts_cold_protected_pages_and_recovers_hit_rate() {
    let permit = permit(&permit_gate(1));
    for shard_pages in [3usize, 8usize] {
        let cache = PhysicalFrameCache::new(shard_pages * PAGE_BYTES);
        let mut keys = same_shard_pages();
        let phase1: Vec<_> = keys.by_ref().take(shard_pages).collect();
        let phase2: Vec<_> = keys.by_ref().take(2).collect();

        // Phase 1 promotes every slot in the shard to referenced/protected.
        for (index, &key) in phase1.iter().enumerate() {
            drop(load_byte(&cache, key, &permit, index as u8));
            assert!(cache.pin(key, &permit).unwrap().is_some());
        }

        // Phase 2 shifts to a 2-page hot set; bounded protected tier must allow
        // both new pages to gain a second touch and hit cleanly instead of thrashing.
        let mut phase2_hits = 0usize;
        for round in 0..8usize {
            for (slot, &key) in phase2.iter().enumerate() {
                if let Some(guard) = cache.pin(key, &permit).unwrap() {
                    assert_eq!(guard.bytes()[0], 0xa0 + slot as u8);
                    phase2_hits += 1;
                } else {
                    let guard = load_byte(&cache, key, &permit, 0xa0 + slot as u8);
                    assert_eq!(guard.bytes()[0], 0xa0 + slot as u8);
                }
            }
            if round == 0 {
                assert!(cache.stats().evictions >= 2);
            }
        }
        // Only the initial 2 misses on round 0; rounds 1..8 must hit 100% (14/16).
        assert_eq!(phase2_hits, 14, "shard_pages={shard_pages}");
    }
}

#[test]
fn tiny_and_non_divisible_budgets_and_loader_panic_unwind_cleanly() {
    let permit = permit(&permit_gate(1));
    for budget in [0usize, 17, SHARD_COUNT * PAGE_BYTES - 1] {
        let cache = PhysicalFrameCache::new(budget);
        assert_eq!(cache.stats().capacity_bytes, budget as u64);
        let key = page(0);
        let result = cache.pin_or_load(key, &permit, |buf| {
            buf.fill(0x5a);
            Ok(())
        });
        if budget < PAGE_BYTES {
            assert!(matches!(
                result,
                Err(FrameCacheDenial::ExceedsCapacity { .. })
            ));
        } else if budget < PAGE_BYTES * SHARD_COUNT {
            assert!(result.is_ok());
        }
        assert!(cache.stats().resident_bytes <= budget as u64);
    }

    let cache = PhysicalFrameCache::new(PAGE_BYTES);
    let mut keys = same_shard_pages();
    let panicking = keys.next().unwrap();
    let successor = keys.next().unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = cache.pin_or_load(panicking, &permit, |_| panic!("simulated media panic"));
    }));
    assert!(caught.is_err());
    assert_eq!(cache.stats().resident_bytes, 0);
    assert_eq!(cache.stats().pinned_frames, 0);
    assert_eq!(load_byte(&cache, successor, &permit, 0x77).bytes()[0], 0x77);
}

#[test]
fn clean_pin_policy_counts_shared_leases_and_distinct_frames() {
    let cache = PhysicalFrameCache::with_pin_limits(3 * PAGE_BYTES, 1, 2);
    let permit = permit(&permit_gate(1));
    let artifact = RecordArtifactFile::RootManifest { generation: 1 };
    let complete = super::FrameKey::new(
        RecordFrameCoordinate::new(artifact, 0, PAGE_BYTES as u32).unwrap(),
        ExtentAllocationGeneration::OPENED,
    )
    .for_complete_artifact();

    let first = load_byte(&cache, complete, &permit, 0x72);
    assert!(matches!(
        cache.pin_or_load(page(1), &permit, |_| panic!(
            "pin pressure reached payload media"
        )),
        Err(FrameCacheDenial::PinnedFramesExceeded {
            current: 1,
            limit: 1
        })
    ));
    let (_, shared) = cache
        .pin_complete_artifact(artifact, PAGE_BYTES as u32)
        .unwrap()
        .unwrap();
    assert_eq!(first.bytes().as_ptr(), shared.bytes().as_ptr());
    assert!(matches!(
        cache.pin_complete_artifact(artifact, PAGE_BYTES as u32),
        Err(FrameCacheDenial::PinLeasesExceeded {
            current: 2,
            limit: 2
        })
    ));
    assert!(matches!(
        cache.pin(complete, &permit),
        Err(FrameCacheDenial::PinLeasesExceeded {
            current: 2,
            limit: 2
        })
    ));
    drop(first);
    assert!(matches!(
        cache.pin_or_load(page(1), &permit, |_| panic!(
            "the shared pin still owns the frame"
        )),
        Err(FrameCacheDenial::PinnedFramesExceeded {
            current: 1,
            limit: 1
        })
    ));
    drop(shared);
    assert!(matches!(
        cache.pin_or_load(page(1), &permit, |_| Err(std::io::Error::other(
            "interrupted load"
        ))),
        Err(FrameCacheDenial::LoadFailed(_))
    ));
    assert_eq!(load_byte(&cache, page(2), &permit, 0x41).bytes()[0], 0x41);
}
