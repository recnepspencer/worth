mod capacity;
mod cost;
mod generation;
mod serving;

use std::num::NonZeroUsize;

use worth_store_physical_format::{
    ExtentAllocationGeneration, RecordArtifactFile, RecordFrameCoordinate,
};

use super::super::executor::{AdmissibleWork, IoLane, IoPermit, IoPermitGate, IoPermitGateLimits};
use super::slab::PAGE_BYTES;
use super::{FrameKey, PhysicalFrameCache, PinnedFrameGuard};

fn permit_gate(concurrency: usize) -> IoPermitGate {
    IoPermitGate::new(IoPermitGateLimits::new(
        NonZeroUsize::new(concurrency).unwrap(),
        NonZeroUsize::MIN,
    ))
}

fn permit(gate: &IoPermitGate) -> IoPermit {
    gate.acquire(&AdmissibleWork::shutdown_bound(IoLane::ForegroundRead))
        .unwrap()
}

fn page(index: usize) -> FrameKey {
    frame(index, PAGE_BYTES, ExtentAllocationGeneration::OPENED)
}

fn frame(index: usize, len: usize, generation: ExtentAllocationGeneration) -> FrameKey {
    FrameKey::new(
        RecordFrameCoordinate::new(
            RecordArtifactFile::ExtentArena { arena: 1 },
            (index * PAGE_BYTES) as u64,
            len as u32,
        )
        .unwrap(),
        generation,
    )
}

fn same_shard_pages() -> impl Iterator<Item = FrameKey> {
    let shard = page(0).address().shard_index();
    (0..)
        .map(page)
        .filter(move |key| key.address().shard_index() == shard)
}

fn load_byte<'a>(
    cache: &'a PhysicalFrameCache,
    key: FrameKey,
    permit: &IoPermit,
    byte: u8,
) -> PinnedFrameGuard<'a> {
    cache
        .pin_or_load(key, permit, |bytes| {
            bytes.fill(byte);
            Ok(())
        })
        .unwrap()
}
