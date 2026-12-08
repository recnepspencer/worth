use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Barrier;

use worth_store_physical_format::ExtentAllocationGeneration;

use super::{frame, permit, permit_gate, PhysicalFrameCache, PAGE_BYTES};
use crate::physical_runtime::cache::FrameCacheDenial;

const READERS: usize = 16;
const FRAME_COUNT: usize = 4096;
const OPS_PER_READER: usize = 20_480;

#[test]
fn concurrent_reads_misses_evictions_and_generation_advances_preserve_frame_identity() {
    let cache = PhysicalFrameCache::new(1024 * 1024);
    let gate = permit_gate(READERS);
    let start = Barrier::new(READERS);
    let generations: Vec<_> = (0..FRAME_COUNT).map(|_| AtomicU64::new(0)).collect();

    std::thread::scope(|scope| {
        for reader in 0..READERS {
            let (cache, gate, start, generations) = (&cache, &gate, &start, &generations);
            scope.spawn(move || exercise_cache(reader, cache, gate, start, generations));
        }
    });

    let stats = cache.stats();
    assert_eq!(stats.pinned_frames, 0);
    assert!(stats.hits > 0 && stats.misses > 0 && stats.evictions > 0);
    assert!(stats.resident_bytes <= stats.capacity_bytes);

    // With all threads joined, each byte of residency must be attributable to a
    // visible current frame. This catches leaked invalidated or loading entries.
    let permit = permit(&gate);
    let resident_pages = generations
        .iter()
        .enumerate()
        .filter(|(index, sequence)| {
            let key = frame(
                *index,
                PAGE_BYTES,
                generation(sequence.load(Ordering::Relaxed)),
            );
            cache.pin(key, &permit).unwrap().is_some()
        })
        .count();
    assert_eq!(stats.resident_bytes, (resident_pages * PAGE_BYTES) as u64);
    assert_eq!(cache.stats().pinned_frames, 0);
}

fn exercise_cache(
    reader: usize,
    cache: &PhysicalFrameCache,
    gate: &super::IoPermitGate,
    start: &Barrier,
    generations: &[AtomicU64],
) {
    let permit = permit(gate);
    let mut random = (reader + 1) as u64;
    let mut reads = 0;
    start.wait();
    for step in 0..OPS_PER_READER {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        if step % 32 == 0 {
            // One writer per address. Readers intentionally race its advance.
            let index = ((step / 32) % (FRAME_COUNT / READERS)) * READERS + reader;
            let counter = &generations[index];
            let sequence = counter.load(Ordering::Relaxed);
            let old = frame(index, PAGE_BYTES, generation(sequence));
            cache
                .invalidate_extent_range(old.extent_range().unwrap(), generation(sequence + 1))
                .unwrap();
            counter.store(sequence + 1, Ordering::Release);
            assert!(matches!(
                cache.pin(old, &permit),
                Err(FrameCacheDenial::GenerationMismatch { .. })
            ));
        }

        let index = (random as usize) % if step % 4 == 0 { FRAME_COUNT } else { 128 };
        let sequence = generations[index].load(Ordering::Acquire);
        let requested = generation(sequence);
        let key = frame(index, PAGE_BYTES, requested);
        let mut data = [0; 16];
        data[..8].copy_from_slice(&(index as u64).to_le_bytes());
        data[8..].copy_from_slice(&sequence.to_le_bytes());
        match cache.pin_or_load(key, &permit, |bytes| {
            bytes[..data.len()].copy_from_slice(&data);
            Ok(())
        }) {
            Ok(guard) => {
                assert_eq!(&guard.bytes()[..data.len()], data);
                assert_eq!(guard.bytes().len(), PAGE_BYTES);
                reads += 1;
            }
            Err(FrameCacheDenial::GenerationMismatch { current, .. }) => {
                assert!(current > requested);
            }
            Err(
                FrameCacheDenial::LoadInProgress
                | FrameCacheDenial::CapacityReserved { .. }
                | FrameCacheDenial::CapacityPinned { .. },
            ) => {}
            Err(error) => panic!("unexpected cache refusal: {error}"),
        }

        if step % 256 == 0 {
            let stats = cache.stats();
            assert!(stats.resident_bytes <= stats.capacity_bytes);
        }
    }
    assert!(reads > OPS_PER_READER / 2);
}

fn generation(sequence: u64) -> ExtentAllocationGeneration {
    ExtentAllocationGeneration::at_durable_barrier(1, sequence)
        .unwrap_or(ExtentAllocationGeneration::OPENED)
}
