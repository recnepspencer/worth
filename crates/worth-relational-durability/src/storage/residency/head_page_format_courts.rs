//! `REG10` paged head images (a public-surface court of the page format the
//! region codec reads): the page split is an exact inverse, a page admits only
//! its own range, and a point read extracts exactly one slot.
use std::collections::BTreeMap;

use worth_relational_contracts::internal_port::identity::data::{
    EntityId, KindId, PartitionId, RelationId, VersionId,
};
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::*;
use worth_relational_storage::internal_port::storage::data::region_head_pages::rows::{
    bitset_words, empty_image, sparse_bitset,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::split::{
    merge_head_pages, slot_image, split_head_image,
};
use worth_relational_storage::internal_port::storage::data::region_head_pages::{
    RegionHeadPageRef, RegionHeadPageRoster,
};
use worth_relational_storage::internal_port::storage::data::RecordLifecycleState;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;

/// Entity rows stored in a physical order unrelated to their logical slots,
/// spanning three pages, with bits, adjacency and one relation row.
fn captured_image() -> PartitionCheckpointImage {
    let slots = [70_u64, 0, 33, 5];
    let mut entities = empty_image::<EntityCheckpointImageKind>();
    for (index, slot) in slots.iter().enumerate() {
        entities.slots.push(*slot);
        entities.generations.push(index as u32 + 1);
        entities.lifecycle.push(RecordLifecycleState::Live);
        entities.kind_ids.push(Some(KindId(1)));
        entities
            .metadata_history
            .push(vec![VersionedEntityMetadataImage {
                effective_at: VersionId(*slot + 1),
                retired_at: None,
                generation: index as u32 + 1,
                kind_id: KindId(1),
                lineage_id: None,
                authoritative_aspect_state: None,
            }]);
        entities.created_at.push(VersionId(*slot + 1));
        entities.retired_at.push(None);
        entities.aspect_versions.push(BTreeMap::new());
        entities.field_revisions.push(None);
        entities.extra.push(EntityExtraImage {
            structural_fingerprint: None,
            lineage_id: None,
            authoritative_aspect_state: None,
        });
        entities.diagnostics_enrichment.push(BTreeMap::new());
        entities.branch_pins.push(0);
        entities.replay_pins.push(0);
        entities.snapshot_pins.push(index as u32);
    }
    entities.live_bitset = sparse_bitset(vec![(0, 1 | 1 << 5 | 1 << 33), (1, 1 << 6)]);
    entities.reclaimable_bitset = sparse_bitset(vec![(1, 1 << 40)]);
    let mut relations = empty_image::<RelationCheckpointImageKind>();
    let endpoints = || RelationEndpointsImage {
        source: EntityId::new(PartitionId(4), 0, 1),
        target: EntityId::new(PartitionId(4), 5, 4),
    };
    relations.slots.push(2);
    relations.generations.push(1);
    relations.lifecycle.push(RecordLifecycleState::Live);
    relations.kind_ids.push(Some(KindId(2)));
    relations
        .metadata_history
        .push(vec![VersionedRelationMetadataImage {
            effective_at: VersionId(9),
            retired_at: None,
            generation: 1,
            kind_id: KindId(2),
            endpoints: endpoints(),
            authoritative_aspect_state: None,
        }]);
    relations.created_at.push(VersionId(9));
    relations.retired_at.push(None);
    relations.aspect_versions.push(BTreeMap::new());
    relations.field_revisions.push(None);
    relations.extra.push(RelationExtraImage {
        endpoints: Some(endpoints()),
        authoritative_aspect_state: None,
    });
    relations.diagnostics_enrichment.push(BTreeMap::new());
    relations.branch_pins.push(0);
    relations.replay_pins.push(0);
    relations.snapshot_pins.push(0);
    relations.live_bitset = sparse_bitset(vec![(0, 1 << 2)]);
    let relation = RelationId::new(PartitionId(4), 2, 1);
    let entry = |slot| DurableAdjacencyEntry {
        slot,
        relations: vec![relation],
        structural_revisions: vec![(KindId(2), VersionId(9))],
    };
    PartitionCheckpointImage {
        partition_id: PartitionId(4),
        entity_arena: entities,
        relation_arena: relations,
        adjacency: vec![entry(0)],
        reverse_adjacency: vec![entry(5)],
    }
}

#[test]
fn split_pages_merge_back_to_the_captured_image() {
    let original = captured_image();
    let mut summary = original.clone();
    let pages = split_head_image(&mut summary).unwrap();
    let geometry: Vec<_> = pages
        .iter()
        .map(|page| (page.domain, page.first_slot))
        .collect();
    assert_eq!(
        geometry,
        [
            (SlotDomain::Entity, 0),
            (SlotDomain::Entity, 32),
            (SlotDomain::Entity, 64),
            (SlotDomain::Entity, 96),
            (SlotDomain::Relation, 0),
        ],
        "every slot range holding a row, an entry or a bit has a page"
    );
    assert!(summary.entity_arena.generations.is_empty() && summary.adjacency.is_empty());
    merge_head_pages(&mut summary, pages).unwrap();
    assert_eq!(summary.entity_arena.slots, original.entity_arena.slots);
    assert_eq!(
        summary.entity_arena.snapshot_pins,
        original.entity_arena.snapshot_pins
    );
    assert_eq!(
        summary.entity_arena.metadata_history,
        original.entity_arena.metadata_history
    );
    assert_eq!(
        bitset_words(&summary.entity_arena.live_bitset),
        bitset_words(&original.entity_arena.live_bitset)
    );
    assert_eq!(
        bitset_words(&summary.entity_arena.reclaimable_bitset),
        bitset_words(&original.entity_arena.reclaimable_bitset)
    );
    assert_eq!(summary.relation_arena, original.relation_arena);
    assert_eq!(summary.adjacency, original.adjacency);
    assert_eq!(summary.reverse_adjacency, original.reverse_adjacency);
}

#[test]
fn a_missing_or_duplicated_page_refuses_the_merge() {
    let mut summary = captured_image();
    let mut pages = split_head_image(&mut summary).unwrap();
    let removed = pages.remove(0);
    assert_eq!(
        merge_head_pages(&mut summary.clone(), pages.clone()),
        Err(Cause::Damaged)
    );
    pages.insert(0, removed.clone());
    pages.push(removed);
    assert_eq!(merge_head_pages(&mut summary, pages), Err(Cause::Damaged));
}

#[test]
fn a_page_admits_only_rows_and_bits_inside_its_range() {
    let mut summary = captured_image();
    let pages = split_head_image(&mut summary).unwrap();
    let reference = |page: &worth_relational_storage::internal_port::storage::data::region_head_pages::RegionHeadPage| RegionHeadPageRef {
        domain: page.domain,
        first_slot: page.first_slot,
        locator: RelationalDurableMemberLocator {
            sha256: [0; 32],
            length: 1,
        },
        kinds: Default::default(),
        content: Default::default(),
    };
    for page in &pages {
        page.admit_for(&reference(page)).unwrap();
    }
    let mut escaped = pages[0].clone();
    escaped.partition.entity_arena.slots[0] = 40;
    assert_eq!(
        escaped.admit_for(&reference(&pages[0])),
        Err(Cause::Damaged)
    );
    let mut foreign_bit = pages[0].clone();
    foreign_bit.partition.entity_arena.live_bitset = sparse_bitset(vec![(0, 1 << 40)]);
    assert_eq!(
        foreign_bit.admit_for(&reference(&pages[0])),
        Err(Cause::Damaged)
    );
    let mut unplaced = pages[0].clone();
    unplaced.physical.pop();
    assert_eq!(
        unplaced.admit_for(&reference(&pages[0])),
        Err(Cause::Damaged)
    );
    let mut relocated = reference(&pages[0]);
    relocated.first_slot = 32;
    assert_eq!(pages[0].admit_for(&relocated), Err(Cause::Damaged));
}

#[test]
fn a_point_read_extracts_exactly_its_slot() {
    let mut summary = captured_image();
    let pages = split_head_image(&mut summary).unwrap();
    let one = slot_image(pages[0].clone(), 5).unwrap().unwrap();
    assert_eq!(one.entity_arena.slots, [5]);
    assert_eq!(one.entity_arena.generations, [4]);
    assert_eq!(bitset_words(&one.entity_arena.live_bitset), [(0, 1 << 5)]);
    assert_eq!(
        one.reverse_adjacency
            .iter()
            .map(|e| e.slot)
            .collect::<Vec<_>>(),
        [5]
    );
    assert!(one.adjacency.is_empty() && one.relation_arena.generations.is_empty());
    assert_eq!(slot_image(pages[0].clone(), 7).unwrap(), None);
    assert_eq!(slot_image(pages[0].clone(), 40), Err(Cause::Damaged));
}

#[test]
fn the_roster_locates_aligned_ascending_pages_only() {
    let page = |domain, first_slot| RegionHeadPageRef {
        domain,
        first_slot,
        locator: RelationalDurableMemberLocator {
            sha256: [first_slot as u8; 32],
            length: 1,
        },
        kinds: Default::default(),
        content: Default::default(),
    };
    let roster = RegionHeadPageRoster {
        pages: vec![
            page(SlotDomain::Entity, 0),
            page(SlotDomain::Entity, 64),
            page(SlotDomain::Relation, 0),
        ],
    };
    roster.validate().unwrap();
    assert_eq!(
        roster
            .page_for(SlotDomain::Entity, 70)
            .map(|p| p.first_slot),
        Some(64)
    );
    assert!(roster.page_for(SlotDomain::Entity, 40).is_none());
    assert!(roster.page_for(SlotDomain::Relation, 31).is_some());
    let unaligned = RegionHeadPageRoster {
        pages: vec![page(SlotDomain::Entity, 3)],
    };
    assert!(unaligned.validate().is_err());
    let descending = RegionHeadPageRoster {
        pages: vec![page(SlotDomain::Entity, 64), page(SlotDomain::Entity, 0)],
    };
    assert!(descending.validate().is_err());
    // A page summary must name a subtree inside its own page, and only an
    // entity page carries adjacency subtrees.
    let subtree = |key| {
        worth_relational_storage::internal_port::storage::substrate::digest_index::aligned::AlignedSubtree {
        key,
        bit: 128,
        digest: [7; 32],
    }
    };
    let mut escaped = page(SlotDomain::Entity, 64);
    escaped.content.records = Some(subtree(3));
    assert!(RegionHeadPageRoster {
        pages: vec![escaped]
    }
    .validate()
    .is_err());
    let mut inside = page(SlotDomain::Entity, 64);
    inside.content.records = Some(subtree(70));
    assert!(RegionHeadPageRoster {
        pages: vec![inside]
    }
    .validate()
    .is_ok());
    let mut adjacent = page(SlotDomain::Relation, 0);
    adjacent.content.adjacency = Some(subtree(1));
    assert!(RegionHeadPageRoster {
        pages: vec![adjacent]
    }
    .validate()
    .is_err());
}
