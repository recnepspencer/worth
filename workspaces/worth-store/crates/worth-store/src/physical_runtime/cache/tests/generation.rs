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
        .invalidate_address_generation(old.address(), next)
        .unwrap();
    assert!(matches!(
        cache.pin_or_load(old, &permit, |_| panic!("stale request reached media")),
        Err(FrameCacheDenial::GenerationMismatch { current, requested })
            if current == next && requested == ExtentAllocationGeneration::OPENED
    ));

    drop(load_byte(&cache, current_key, &permit, 0x02));
    assert!(cache.invalidate(old).is_err());
    assert!(cache
        .invalidate_address_generation(old.address(), ExtentAllocationGeneration::OPENED)
        .is_err());
    cache
        .invalidate_address_generation(old.address(), next)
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
        .invalidate_address_generation(old.address(), next)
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
fn invalidating_a_loading_key_prevents_late_publication() {
    let cache = PhysicalFrameCache::new(2 * PAGE_BYTES * SHARD_COUNT);
    let permit = permit(&permit_gate(1));
    let key = page(0);

    let result = cache.pin_or_load(key, &permit, |bytes| {
        assert!(matches!(
            cache.pin_or_load(key, &permit, |_| panic!("duplicate issued a load")),
            Err(FrameCacheDenial::LoadInProgress)
        ));
        assert!(cache.invalidate(key).unwrap());
        bytes.fill(0x01);
        drop(load_byte(&cache, key, &permit, 0x02));
        Ok(())
    });
    assert!(matches!(
        result,
        Err(FrameCacheDenial::InvalidatedDuringLoad)
    ));
    assert_eq!(
        cache.pin(key, &permit).unwrap().unwrap().bytes(),
        &[0x02; PAGE_BYTES]
    );
    assert_eq!(cache.stats().resident_bytes, PAGE_BYTES as u64);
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
