use std::io;

use worth_store_physical_format::ExtentAllocationGeneration;

use super::{
    frame, load_byte, page, permit, permit_gate, same_shard_pages, PhysicalFrameCache, PAGE_BYTES,
};
use crate::physical_runtime::cache::{FrameCacheDenial, SHARD_COUNT};

#[test]
fn generation_fence_survives_eviction_and_rejects_stale_loads_and_invalidation() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let mut keys = same_shard_pages();
    let old = keys.next().unwrap();
    let competitor = keys.next().unwrap();
    let next = ExtentAllocationGeneration::at_durable_barrier(1, 7).unwrap();
    let current_key = frame(0, PAGE_BYTES, next);

    drop(load_byte(&cache, old, &permit, 0x01));
    drop(load_byte(&cache, competitor, &permit, 0x03));
    assert!(cache.pin(old, &permit).unwrap().is_none());
    cache
        .invalidate_extent_range(old.extent_range().unwrap(), next)
        .unwrap();
    assert!(matches!(
        cache.pin_or_load(old, &permit, |_| panic!("stale request reached media")),
        Err(FrameCacheDenial::GenerationMismatch { current, requested })
            if current == next && requested == ExtentAllocationGeneration::OPENED
    ));

    drop(load_byte(&cache, current_key, &permit, 0x02));
    cache.evict_clean(old);
    assert!(cache
        .invalidate_extent_range(
            old.extent_range().unwrap(),
            ExtentAllocationGeneration::OPENED
        )
        .is_err());
    cache
        .invalidate_extent_range(old.extent_range().unwrap(), next)
        .unwrap();
    assert_eq!(
        cache.pin(current_key, &permit).unwrap().unwrap().bytes(),
        &[0x02; PAGE_BYTES]
    );
    drop(load_byte(&cache, competitor, &permit, 0x03));
    assert!(cache.pin(current_key, &permit).unwrap().is_none());
    assert!(cache.pin(old, &permit).is_err());
    assert_eq!(
        load_byte(&cache, current_key, &permit, 0x04).bytes(),
        &[0x04; PAGE_BYTES]
    );
}

#[test]
fn advancing_an_address_invalidates_all_lengths_and_releases_old_pins_on_drop() {
    let cache = PhysicalFrameCache::new(3 * PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let old = page(0);
    let old_short = frame(0, 503, ExtentAllocationGeneration::OPENED);
    let next = ExtentAllocationGeneration::at_durable_barrier(0, 8).unwrap();

    let pinned = load_byte(&cache, old, &permit, 0x01);
    drop(load_byte(&cache, old_short, &permit, 0x03));
    cache
        .invalidate_extent_range(old.extent_range().unwrap(), next)
        .unwrap();

    assert!(cache.pin(old, &permit).is_err());
    assert!(cache.pin(old_short, &permit).is_err());
    assert_eq!(cache.stats().resident_bytes, PAGE_BYTES as u64);
    let current = load_byte(&cache, frame(0, PAGE_BYTES, next), &permit, 0x02);
    assert_eq!(pinned.bytes(), &[0x01; PAGE_BYTES]);
    assert_eq!(current.bytes(), &[0x02; PAGE_BYTES]);
    assert_eq!(cache.stats().pinned_frames, 2);
    drop(pinned);
    assert_eq!(cache.stats().resident_bytes, PAGE_BYTES as u64);
    assert_eq!(cache.stats().pinned_frames, 1);
}

#[test]
fn recovered_range_invalidation_prevents_late_publication() {
    let cache = PhysicalFrameCache::new(2 * PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let key = page(0);

    let result = cache.pin_or_load(key, &permit, |bytes| {
        assert!(matches!(
            cache.pin_or_load(key, &permit, |_| panic!("duplicate issued a load")),
            Err(FrameCacheDenial::LoadInProgress)
        ));
        cache
            .invalidate_recovered_extent_range(key.extent_range().unwrap(), key.generation())
            .unwrap();
        bytes.fill(0x01);
        drop(load_byte(&cache, key, &permit, 0x02));
        Ok(())
    });
    assert!(matches!(
        result,
        Err(FrameCacheDenial::InvalidatedDuringLoad)
    ));
    assert!(cache.require_current(key).is_ok());
    assert_eq!(
        cache.pin(key, &permit).unwrap().unwrap().bytes(),
        &[0x02; PAGE_BYTES]
    );
    assert_eq!(cache.stats().resident_bytes, PAGE_BYTES as u64);
}

#[test]
fn clean_eviction_keeps_an_in_flight_load_visible() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let key = page(0);

    let loaded = cache
        .pin_or_load(key, &permit, |bytes| {
            cache.evict_clean(key);
            bytes.fill(0x28);
            Ok(())
        })
        .unwrap();
    assert_eq!(loaded.bytes(), &[0x28; PAGE_BYTES]);
    assert_eq!(
        cache.pin(key, &permit).unwrap().unwrap().bytes(),
        loaded.bytes()
    );
}

#[test]
fn close_refuses_an_in_flight_load_at_an_advanced_extent_generation() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let generation = ExtentAllocationGeneration::at_durable_barrier(1, 7).unwrap();
    let key = frame(0, PAGE_BYTES, generation);
    cache
        .invalidate_extent_range(key.extent_range().unwrap(), generation)
        .unwrap();

    let result = cache.pin_or_load(key, &permit, |bytes| {
        cache.close();
        bytes.fill(0x48);
        Ok(())
    });
    assert!(matches!(result, Err(FrameCacheDenial::Closed)));
    assert!(cache.require_current(key).is_ok());
    assert_eq!(cache.stats().resident_bytes, 0);
}

#[test]
fn a_failed_load_releases_its_reservation_without_publishing_bytes() {
    let cache = PhysicalFrameCache::new(PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let mut keys = same_shard_pages();
    let key = keys.next().unwrap();
    let competitor = keys.next().unwrap();

    assert!(matches!(
        cache.pin_or_load(key, &permit, |bytes| {
            assert!(matches!(
                cache.pin_or_load(competitor, &permit, |_| panic!("reservation exceeded budget")),
                Err(FrameCacheDenial::CapacityReserved {
                    capacity_bytes: PAGE_BYTES,
                    reserved_bytes: PAGE_BYTES,
                    requested_bytes: PAGE_BYTES,
                })
            ));
            bytes[0] = 0xff;
            Err(io::Error::other("interrupted read"))
        }),
        Err(FrameCacheDenial::LoadFailed(error)) if error.kind() == io::ErrorKind::Other
    ));
    assert!(cache.pin(key, &permit).unwrap().is_none());
    assert_eq!(cache.stats().resident_bytes, 0);
    assert_eq!(
        load_byte(&cache, competitor, &permit, 0x42).bytes(),
        &[0x42; PAGE_BYTES]
    );
}

#[test]
fn split_and_coalesced_extent_range_reuse_invalidates_overlapping_frames_across_shards() {
    use worth_store_physical_format::{ExtentArenaId, ExtentArenaRange};

    use crate::physical_runtime::executor::RefusalDisposition;

    let cache = PhysicalFrameCache::new(8 * PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let arena = ExtentArenaId::new(1).unwrap();
    let gen1 = ExtentAllocationGeneration::at_durable_barrier(1, 1).unwrap();
    let gen2 = ExtentAllocationGeneration::at_durable_barrier(1, 2).unwrap();
    let floor = ExtentAllocationGeneration::at_durable_barrier(2, 1).unwrap();

    // 1. Split / sub-range reuse: load [0, 8192) at OPENED, then reuse [4096, 8192) at gen1.
    let wide_open = frame(0, 2 * PAGE_BYTES, ExtentAllocationGeneration::OPENED);
    let lower_open = frame(0, PAGE_BYTES, ExtentAllocationGeneration::OPENED);
    let upper_gen1 = frame(1, PAGE_BYTES, gen1);
    drop(load_byte(&cache, wide_open, &permit, 0x11));

    let upper_range = ExtentArenaRange::new(arena, PAGE_BYTES as u64, PAGE_BYTES as u64).unwrap();
    cache.invalidate_extent_range(upper_range, gen1).unwrap();

    let Err(mismatch) = cache.pin(wide_open, &permit) else {
        panic!("split sub-range advance must invalidate wider overlapping frame across shards");
    };
    assert_eq!(
        mismatch.disposition(),
        RefusalDisposition::RetryableBeforeEffects
    );
    assert!(matches!(
        mismatch,
        FrameCacheDenial::GenerationMismatch { current, requested }
            if current == gen1 && requested == ExtentAllocationGeneration::OPENED
    ));
    // Non-overlapping lower sub-range [0, 4096) remains valid at OPENED.
    assert_eq!(
        load_byte(&cache, lower_open, &permit, 0x22).bytes()[0],
        0x22
    );
    // Reused upper sub-range [4096, 8192) loads cleanly at gen1.
    drop(load_byte(&cache, upper_gen1, &permit, 0x33));
    assert_eq!(
        cache.pin(upper_gen1, &permit).unwrap().unwrap().bytes()[0],
        0x33
    );

    // 2. Coalesced / super-range reuse: reuse [0, 8192) at gen2 must invalidate [4096, 8192)@gen1.
    let full_range = ExtentArenaRange::new(arena, 0, (2 * PAGE_BYTES) as u64).unwrap();
    cache.invalidate_extent_range(full_range, gen2).unwrap();
    assert!(matches!(
        cache.pin(upper_gen1, &permit),
        Err(FrameCacheDenial::GenerationMismatch { current, requested })
            if current == gen2 && requested == gen1
    ));
    assert!(matches!(
        cache.pin(lower_open, &permit),
        Err(FrameCacheDenial::GenerationMismatch { current, requested })
            if current == gen2 && requested == ExtentAllocationGeneration::OPENED
    ));
    let wide_gen2 = frame(0, 2 * PAGE_BYTES, gen2);
    drop(load_byte(&cache, wide_gen2, &permit, 0x44));
    assert_eq!(
        cache.pin(wide_gen2, &permit).unwrap().unwrap().bytes()[0],
        0x44
    );

    // 3. Reopen generation floor prevents rewind, detaches older frames, and
    // prunes dominated sub-floor intervals so idempotent floor repeats succeed.
    cache.seed_generation_floor(floor);
    cache.invalidate_extent_range(full_range, floor).unwrap();
    assert!(matches!(
        cache.pin(wide_gen2, &permit),
        Err(FrameCacheDenial::GenerationMismatch { current, requested })
            if current == floor && requested == gen2
    ));
    let fresh = frame(0, 2 * PAGE_BYTES, floor);
    assert_eq!(load_byte(&cache, fresh, &permit, 0x55).bytes()[0], 0x55);

    // 4. Single-origin RefusalDisposition mapping check.
    assert_eq!(
        FrameCacheDenial::ExceedsShardCapacity {
            capacity_bytes: PAGE_BYTES,
            requested_bytes: PAGE_BYTES + 1,
        }
        .disposition(),
        RefusalDisposition::PolicyOrBudgetDenied
    );
    assert_eq!(
        FrameCacheDenial::LoadFailed(io::Error::other("io")).disposition(),
        RefusalDisposition::MediaOrIntegrityFault
    );
}
