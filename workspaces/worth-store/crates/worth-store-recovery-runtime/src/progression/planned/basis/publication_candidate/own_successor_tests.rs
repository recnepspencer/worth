//! Recovery's own successor is the writer's canonical copy-on-write successor.
//!
//! A Home close killed before publishing its collapsed WAL-first root left a
//! candidate recovery could never adopt: replaying the close's commits one
//! root at a time, recovery rewrote a segment membership no commit changed
//! and allocated a block the writer never did. Every root it published after
//! that sat one segment block past the writer's, so the candidate collapsed
//! onto the writer's roots failed its segment frontier and recovery refused
//! the Home as damaged.
use std::collections::BTreeMap;

use worth_store_physical_format::{
    durable_frame_seal,
    store_namespace::{ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion},
    CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, DurableFreeSpaceManifestHeader,
    ExtentArenaId, ExtentArenaRange, PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalPageId, PhysicalRootRoutingBlock, PhysicalSegmentId,
    PhysicalSegmentMembershipBlock, RecordAnchorTable, RecordSegmentPageManifestEntry,
    RootSelectorIdentity, RootSelectorRole, SelectedRecordContentClass,
    SelectedRecordRouteMetadata,
};

use super::*;
use crate::progression::planned::basis::{RecoveryBaseImagePlanBody, RecoverySelectedSegmentPage};

mod free_space_height;

const TREE: u64 = 7;
const CAPACITY: u16 = 4;
/// The selected root's generation; its segment membership is one leaf
/// written at generation 2, so its segment frontier is block 2.
const SELECTED: u64 = 3;
const SEGMENT_FRONTIER: u64 = 2;

#[test]
fn unchanged_segment_membership_keeps_the_selected_segment_root_and_frontier() {
    let selected = Selected::new();
    let (root, artifacts) = selected.successor(vec![page(6)]);
    assert_eq!(
        root.segment_root(),
        selected.base.selected_root().segment_root()
    );
    assert_eq!(root.next_segment_block(), SEGMENT_FRONTIER);
    assert!(
        !artifacts
            .iter()
            .any(|artifact| matches!(artifact, RecordArtifactFile::SegmentMembershipBlock { .. })),
        "no segment block is written for unchanged membership: {artifacts:?}"
    );
    // The routes did change: their leaf is path-copied at the routing frontier.
    assert!(artifacts.contains(&RecordArtifactFile::RootRoutingBlock {
        generation: SELECTED + 1,
        block: 2,
    }));
}

#[test]
fn changed_segment_membership_allocates_from_the_selected_frontier() {
    let (root, artifacts) = Selected::new().successor(vec![page(7)]);
    assert_eq!(root.next_segment_block(), SEGMENT_FRONTIER + 1);
    let written: Vec<_> = artifacts
        .into_iter()
        .filter(|artifact| matches!(artifact, RecordArtifactFile::SegmentMembershipBlock { .. }))
        .collect();
    assert_eq!(
        written,
        [RecordArtifactFile::SegmentMembershipBlock {
            generation: SELECTED + 1,
            block: SEGMENT_FRONTIER,
        }]
    );
}

struct Selected {
    base: RecoveryBaseImagePlan,
    source: RecoverySelectedSourceInventory,
}

impl Selected {
    fn new() -> Self {
        let format = format();
        let routing = PhysicalRootRoutingBlock::leaf(
            TREE,
            SELECTED,
            1,
            vec![route(1, 0), route(2, 4096)],
            CAPACITY,
        )
        .unwrap();
        let routing_root = routing.reference(
            durable_frame_seal(&routing.encode(format))
                .expect("an encoded block is a sealed frame"),
        );
        let segments =
            PhysicalSegmentMembershipBlock::leaf(TREE, 2, 1, vec![page(6)], CAPACITY).unwrap();
        let segment_root = segments.reference(
            durable_frame_seal(&segments.encode(format))
                .expect("an encoded block is a sealed frame"),
        );
        let free = DurableFreeSpaceManifestHeader::new(
            SELECTED, TREE, CAPACITY, 16, 0, 1, 1, 3, 2, 8192, 4096, 1, None,
        )
        .unwrap();
        let root = DurablePhysicalRootManifest::builder(
            SELECTED,
            TREE,
            CAPACITY,
            durable_frame_seal(&free.encode(format)).expect("an encoded block is a sealed frame"),
        )
        .record_count(2)
        .next_block(2)
        .next_segment_block(SEGMENT_FRONTIER)
        .routing_root(Some(routing_root))
        .segment_root(Some(segment_root))
        .admit()
        .unwrap();
        let selector = DurableRootSelector::new(
            StoreNamespaceIdentityRecord::new(
                StoreNamespaceVersion::CURRENT,
                ProposedStoreIdentity::from_nonzero_bytes([1; 16]).unwrap(),
            )
            .published_identity(),
            format,
            RootSelectorIdentity::new(SELECTED).unwrap(),
            RootSelectorRole::Current,
            SELECTED,
            None,
            None,
        )
        .unwrap();
        let base = RecoveryBaseImagePlan {
            inner: vec![RecoveryBaseImagePlanBody {
                selected_selector: selector,
                selected_root: root,
                latest_blob_publication: None,
                latest_blob_quarantine: None,
                tier_epoch_anchor: None,
                record_anchors: RecordAnchorTable::EMPTY,
                derived_family_directory: None,
                selected_root_topology: Box::new([(routing_root, routing)]),
                destination_generation: SELECTED + 1,
                actions: Box::new([]),
                segment_updates: Box::new([]),
                manifests: Box::new([]),
                root_states: Box::new([]),
                release_head_replay: None,
                source_artifacts: Box::new([]),
            }],
        };
        let membership_artifact = RecordArtifactFile::SegmentMembershipBlock {
            generation: 2,
            block: 1,
        };
        let source = RecoverySelectedSourceInventory {
            free_space: free,
            segment_pages: BTreeMap::from([(
                (1, 1),
                RecoverySelectedSegmentPage {
                    entry: page(6),
                    routing_identity: [0; 32],
                    membership_artifact,
                },
            )]),
            segment_topology: BTreeMap::from([((2, 1), segments)]),
            free_entries: Box::new([]),
            free_topology: BTreeMap::new(),
            source_artifacts: Box::new([]),
        };
        Self { base, source }
    }

    /// Recovery's own successor after a replayed commit that adds record 3
    /// and leaves segment membership `pages`.
    fn successor(
        &self,
        pages: Vec<RecordSegmentPageManifestEntry>,
    ) -> (DurablePhysicalRootManifest, Vec<RecordArtifactFile>) {
        let final_inventory = inventory::FinalInventory {
            placements: vec![route(1, 0), route(2, 4096), route(3, 8192)],
            segments: pages,
            free: Vec::new(),
            next_segment: 1,
            next_page: 1,
            next_extent: 4,
            next_arena: 2,
            capacity: CAPACITY,
            last_inline_record: None,
            last_inline_segment: None,
        };
        let mut allowance = PlanningResidentAllowance::new(0, 1 << 22).unwrap();
        let (root, build) = build_new(
            &self.base,
            &self.source,
            &final_inventory,
            format(),
            false,
            &mut allowance,
        )
        .unwrap();
        let artifacts = build.artifacts.iter().map(|item| item.artifact).collect();
        (root, artifacts)
    }
}

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

/// Record `ordinal`, in its own extent of arena 1 at `offset`.
fn route(ordinal: u64, offset: u64) -> CurrentPhysicalRecordPlacement {
    let generation = PhysicalGeneration::from_raw(1).unwrap();
    let cell = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(ordinal).unwrap())
        .with_extent_generation(generation);
    let range = ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), offset, 4096).unwrap();
    let metadata =
        SelectedRecordRouteMetadata::primary(SelectedRecordContentClass::Opaque).unwrap();
    CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::new_selected(
            PersistedRecordIdentity::new([1; 16], ordinal).unwrap(),
            cell,
            100,
            range,
            metadata,
        )
        .unwrap(),
    )
}

/// Page 1 of segment 1, held by data segment generation `data`.
fn page(data: u64) -> RecordSegmentPageManifestEntry {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let segment = PhysicalSegmentId::from_raw(1).unwrap();
    RecordSegmentPageManifestEntry::new(
        authority
            .page_cell(segment, PhysicalPageId::from_raw(1).unwrap())
            .with_page_generation(PhysicalGeneration::from_raw(1).unwrap()),
        authority
            .segment_cell(segment)
            .with_segment_generation(PhysicalGeneration::from_raw(data).unwrap()),
        1,
        0,
    )
    .unwrap()
}
