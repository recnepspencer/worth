//! Encoded routing and segment-membership blocks, the references their
//! parents hold, and the production fresh admission the carried courts
//! compare against.
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    certification_crc32c_invocations, durable_frame_seal, CurrentPhysicalRecordPlacement,
    DurableExtentRecordPlacement, ExtentArenaId, ExtentArenaRange, ManifestBlockReference,
    PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalPageId, PhysicalRootRoutingBlock, PhysicalSegmentId, PhysicalSegmentMembershipBlock,
    PhysicalTreeIdentity, RecordArtifactFile, RecordFrameCoordinate,
    RecordSegmentPageManifestEntry, RootRoutingBlockScopeIdentity, SegmentManifestBlockReference,
    SegmentMembershipBlockScopeIdentity,
};

use super::super::load::ResidentAdmissionContext;
use super::super::root_tree::{
    admit_resident_root_routing_block, admit_resident_segment_membership_block,
};
use super::support::*;
use crate::physical_runtime::lifecycle::LifecycleCoordinator;
use crate::physical_runtime::ResidentAdmissionCounterCells;

pub(super) const TREE: u64 = 71;
pub(super) const GENERATION: u64 = 5;
pub(super) const CAPACITY: u16 = 8;

pub(super) fn id(ordinal: u64) -> PersistedRecordIdentity {
    PersistedRecordIdentity::new([7; 16], ordinal).unwrap()
}

pub(super) fn route(ordinal: u64) -> CurrentPhysicalRecordPlacement {
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let range =
        ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), ordinal * 4096, 4096).unwrap();
    CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(id(ordinal), extent, 32, range).unwrap(),
    )
}

/// An encoded routing leaf, its parent's reference to it and its artifact.
pub(super) fn routing(block: u64) -> (Vec<u8>, ManifestBlockReference, RecordArtifactFile) {
    let first = block * 10;
    let entries = (first..first + 4).map(route).collect();
    let leaf = PhysicalRootRoutingBlock::leaf(TREE, GENERATION, block, entries, CAPACITY).unwrap();
    let bytes = leaf.encode(format());
    let reference =
        leaf.reference(durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"));
    let artifact = RecordArtifactFile::RootRoutingBlock {
        generation: GENERATION,
        block,
    };
    (bytes, reference, artifact)
}

pub(super) fn membership(
    block: u64,
) -> (Vec<u8>, SegmentManifestBlockReference, RecordArtifactFile) {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(4).unwrap();
    let generation = PhysicalGeneration::from_raw(2).unwrap();
    let entries = (1..=3)
        .map(|page| {
            let page = authority
                .page_cell(segment, PhysicalPageId::from_raw(page).unwrap())
                .with_page_generation(generation);
            let data = authority
                .segment_cell(segment)
                .with_segment_generation(generation);
            RecordSegmentPageManifestEntry::new(page, data, 1, 0).unwrap()
        })
        .collect();
    let leaf =
        PhysicalSegmentMembershipBlock::leaf(TREE, GENERATION, block, entries, CAPACITY).unwrap();
    let bytes = leaf.encode(format());
    let reference =
        leaf.reference(durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"));
    let artifact = RecordArtifactFile::SegmentMembershipBlock {
        generation: GENERATION,
        block,
    };
    (bytes, reference, artifact)
}

pub(super) fn crc_passes<T>(run: impl FnOnce() -> T) -> (T, u64) {
    let before = certification_crc32c_invocations();
    let value = run();
    (value, certification_crc32c_invocations() - before)
}

/// Production fresh admission of `bytes` loaded cold, then its projection.
pub(super) fn fresh_routing(
    lifecycle: &LifecycleCoordinator,
    bytes: &[u8],
    artifact: RecordArtifactFile,
    reference: ManifestBlockReference,
) -> Option<PhysicalRootRoutingBlock> {
    let store = store(91);
    let coordinate = RecordFrameCoordinate::new(artifact, 0, bytes.len() as u32).unwrap();
    let (_pool, _allocation, lease) = loaded_frame(store, coordinate, bytes);
    let scope = PhysicalArtifactScope::root_routing_block(
        store,
        format(),
        RootRoutingBlockScopeIdentity::new(PhysicalTreeIdentity::new(TREE).unwrap(), reference),
        PhysicalByteRange::new(0, bytes.len() as u64).unwrap(),
    );
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let admitted = admit_resident_root_routing_block(&lease, scope, context.clone()).ok()?;
    admitted
        .with_owner_decoder(context, |view| view.project_block(CAPACITY))
        .ok()?
        .ok()
}

pub(super) fn fresh_membership(
    lifecycle: &LifecycleCoordinator,
    bytes: &[u8],
    artifact: RecordArtifactFile,
    reference: SegmentManifestBlockReference,
) -> Option<PhysicalSegmentMembershipBlock> {
    let store = store(92);
    let coordinate = RecordFrameCoordinate::new(artifact, 0, bytes.len() as u32).unwrap();
    let (_pool, _allocation, lease) = loaded_frame(store, coordinate, bytes);
    let scope = PhysicalArtifactScope::segment_membership_block(
        store,
        format(),
        SegmentMembershipBlockScopeIdentity::new(
            PhysicalTreeIdentity::new(TREE).unwrap(),
            reference,
        ),
        PhysicalByteRange::new(0, bytes.len() as u64).unwrap(),
    );
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let admitted = admit_resident_segment_membership_block(&lease, scope, context.clone()).ok()?;
    admitted
        .with_owner_decoder(context, |view| view.project_block(CAPACITY))
        .ok()?
        .ok()
}
