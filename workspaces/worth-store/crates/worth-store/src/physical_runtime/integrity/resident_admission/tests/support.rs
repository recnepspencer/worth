use crate::physical_runtime::cache::staging::PhysicalFrameKey;
pub(super) use crate::physical_runtime::cache::PhysicalFrameCache;
pub(super) use crate::physical_runtime::record_serving::frames::frame_loading::cached_frame::CachedFrameImage;
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::store_namespace::{
    ProposedStoreIdentity, StableStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};
use worth_store_physical_format::{
    DurablePhysicalRootManifest, FreeSpaceBlockReference, FreeSpaceKey, PhysicalPageSizeClass,
    PhysicalRecordFormatDeclaration, RecordArtifactFile, RecordFrameCoordinate,
};

use crate::physical_runtime::lifecycle::LifecycleCoordinator;

pub(super) fn loaded_manifest(
    store: StableStoreIdentity,
    generation: u64,
    bytes: &[u8],
) -> (PhysicalFrameCache, CachedFrameImage) {
    loaded_frame(store, manifest_coordinate(generation, bytes.len()), bytes)
}

pub(super) fn loaded_frame(
    store: StableStoreIdentity,
    coordinate: RecordFrameCoordinate,
    bytes: &[u8],
) -> (PhysicalFrameCache, CachedFrameImage) {
    let cache = PhysicalFrameCache::new(bytes.len() * 16);
    let frame = cache_image(&cache, store, coordinate, |target| {
        target.copy_from_slice(bytes);
        Ok(())
    });
    (cache, frame)
}

pub(super) fn cache_image(
    cache: &PhysicalFrameCache,
    store: StableStoreIdentity,
    coordinate: RecordFrameCoordinate,
    load: impl FnOnce(&mut [u8]) -> std::io::Result<()>,
) -> CachedFrameImage {
    let bytes = cache
        .load_admitted(cache.current_key(coordinate), || {}, load)
        .unwrap()
        .share_bytes();
    CachedFrameImage::new(PhysicalFrameKey::new(store, coordinate), bytes)
}

pub(super) fn manifest_coordinate(generation: u64, length: usize) -> RecordFrameCoordinate {
    RecordFrameCoordinate::new(
        RecordArtifactFile::RootManifest { generation },
        0,
        length as u32,
    )
    .unwrap()
}

pub(super) fn store(byte: u8) -> StableStoreIdentity {
    StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([byte; 16]).unwrap(),
    )
    .published_identity()
}

pub(super) fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder()
        .page_size(PhysicalPageSizeClass::KiB16)
        .admit()
        .unwrap()
}

pub(super) fn manifest_bytes(generation: u64, format: PhysicalRecordFormatDeclaration) -> Vec<u8> {
    let key = FreeSpaceKey::inline(1).unwrap();
    let free_space_root = FreeSpaceBlockReference::new(generation, 1, 0, 41, key, key).unwrap();
    DurablePhysicalRootManifest::builder(generation, 71, 2, 43)
        .free_space_root(Some(free_space_root))
        .admit()
        .unwrap()
        .encode(format)
}

pub(super) fn lifecycle() -> LifecycleCoordinator {
    let lifecycle = LifecycleCoordinator::admitted();
    lifecycle.progress_to_media_owned();
    lifecycle
}

pub(super) fn scope(
    store: StableStoreIdentity,
    format: PhysicalRecordFormatDeclaration,
    generation: u64,
    length: usize,
) -> PhysicalArtifactScope {
    PhysicalArtifactScope::root_manifest(
        store,
        format,
        generation,
        PhysicalByteRange::new(0, length as u64).unwrap(),
    )
    .unwrap()
}
