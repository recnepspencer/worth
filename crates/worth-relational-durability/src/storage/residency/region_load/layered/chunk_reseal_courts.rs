//! Successive sparse edits of a spilled entity chunk (the hub of a
//! high-fanout region) and an inline one: each resealed placement names
//! exactly the members its chunks reach, so a replaced chunk's continuation
//! directory and pages never linger, and each edit's members take over the
//! previous edit's overlay entries, so repeated edits keep a constant charge.
use super::chunk_reseal::{reseal, Collect, Locator, Reached, SlotEdit, Source};
use super::source::{LayeredColdSource, OverlayMember};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_relational_contracts::internal_port::config::data::residency_budget::ResidencyBudget;
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource;
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberCustody;
use worth_relational_storage::internal_port::storage::partition::AdjacencyKindBasis;
use worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::{
    read_chunk_canonical, ChunkResidency, SlotSelection,
};
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::ColdMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::region_placement::{
    RegionChunkPlacement, REGION_CHUNK_LAYOUT,
};
use worth_relational_storage::internal_port::storage::residency::chunked::region_projection::{
    entity_head_version, seal_region_chunks,
};
use worth_relational_storage::internal_port::storage::residency::chunked::slot_projection::AdjacencyEdge;
use worth_relational_storage::internal_port::storage::residency::layered_region::OverlayCustody as _;
use worth_relational_storage::internal_port::storage::residency::working_set::{
    ResidencyPoolKind, WorkingSetAccountant,
};

const LIMIT: u64 = 1 << 24;

/// The sealed members alone: the durable base the first edit reads.
#[derive(Debug)]
struct Members(BTreeMap<Locator, Vec<u8>>);

impl RelationalDurableColdSource for Members {
    fn retain_members(&self, members: &[Locator]) -> Result<RelationalDurableMemberCustody, Cause> {
        if members.iter().any(|member| !self.0.contains_key(member)) {
            return Err(Cause::MissingMember);
        }
        Ok(RelationalDurableMemberCustody::new(()))
    }
    fn read_member(&self, locator: Locator, _: u64) -> Result<Vec<u8>, Cause> {
        self.0.get(&locator).cloned().ok_or(Cause::MissingMember)
    }
    fn read_commit(
        &self,
        _: worth_relational_contracts::internal_port::publication::patch::data::PatchStreamPosition,
        _: u64,
    ) -> Result<Vec<u8>, Cause> {
        Err(Cause::SourceUnavailable)
    }
}

/// Every member a full canonical read of each of `placement`'s chunks reaches.
fn reachable(
    placement: &RegionChunkPlacement,
    source: &Arc<dyn RelationalDurableColdSource>,
    accountant: &Arc<WorkingSetAccountant>,
) -> BTreeSet<Locator> {
    let members = ColdMemberSource::new(source.clone(), LIMIT);
    let reached = Reached(&members, Default::default());
    let residency = ChunkResidency::new(accountant, ResidencyPoolKind::Head);
    for (entry, binding) in &placement.chunks {
        let mut meaning = Collect::default();
        read_chunk_canonical(
            &residency,
            &reached,
            entry.domain(),
            binding,
            SlotSelection::All,
            &mut meaning,
        )
        .unwrap();
    }
    reached.1.into_inner()
}

fn chunk_accountant() -> Arc<WorkingSetAccountant> {
    WorkingSetAccountant::new(ResidencyBudget {
        head_working_set_bytes: 64 << 20,
        historical_working_set_bytes: 64 << 20,
        max_in_flight_fill_bytes: 64 << 20,
        streaming_window_bytes: 4096,
    })
}

/// The chunk-only overlay as publication builds it over the durable base.
fn publish_chunk_members(
    base: &Source,
    placement: &RegionChunkPlacement,
    previous: Option<&LayeredColdSource>,
    added: Vec<(Locator, OverlayMember)>,
) -> Arc<LayeredColdSource> {
    let mut overlay = BTreeMap::new();
    for &member in &placement.members {
        if let Some(entry) = previous.and_then(|layer| layer.entry(member)) {
            overlay.insert(member, entry);
        }
    }
    overlay.extend(added);
    LayeredColdSource::new(base.clone(), overlay)
}

#[test]
fn successive_edits_of_a_spilled_chunk_retire_replaced_members_and_keep_a_constant_charge() {
    let entities = REGION_CHUNK_LAYOUT.chunk_slots + 5;
    let partition = crate::durability::native_region_fixture::hub_partition(
        entities,
        20_000,
        (1, 7, 40),
        8192..8200,
    );
    let sealed = seal_region_chunks(&partition, &mut |_, _| Ok::<(), ()>(())).unwrap();
    let base: Arc<dyn RelationalDurableColdSource> =
        Arc::new(Members(sealed.members.into_iter().collect()));
    let accountant = chunk_accountant();
    let hub_chunk = &sealed.placement.chunks[0].1;
    assert!(
        hub_chunk.continuation_directory_locator().is_some(),
        "the hub's adjacency spills"
    );
    // The hub (slot 0, spilled chunk) and one slot of the inline chunk.
    let edited = [0, REGION_CHUNK_LAYOUT.chunk_slots];
    let mut placement = sealed.placement;
    let mut source = base.clone();
    let mut previous: Option<Arc<LayeredColdSource>> = None;
    let mut charges = Vec::new();
    for marker in 1..=3_u8 {
        let heads = edited
            .iter()
            .map(|&slot| {
                let mut head = entity_head_version(&partition.entity_arena, slot).unwrap();
                head.as_mut()
                    .expect("edited slots are live")
                    .payload
                    .push(marker);
                (
                    slot,
                    SlotEdit {
                        head,
                        adjacency: None,
                    },
                )
            })
            .collect();
        let pool = (&accountant, ResidencyPoolKind::Head);
        let (resealed, added) = reseal(
            &placement,
            &source,
            pool,
            [heads, Default::default()],
            previous.as_deref(),
            LIMIT,
        )
        .unwrap();
        let layered = publish_chunk_members(&base, &resealed, previous.as_deref(), added);
        source = layered.clone();
        assert_eq!(
            reachable(&resealed, &source, &accountant),
            resealed.members.iter().copied().collect::<BTreeSet<_>>(),
            "edit {marker} names exactly the members its chunks reach"
        );
        charges.push(layered.overlay_bytes());
        placement = resealed;
        previous = Some(layered);
    }
    assert!(
        charges.iter().all(|charge| *charge == charges[0]),
        "repeated edits replace, never accumulate, overlay entries: {charges:?}"
    );
}

#[test]
fn editing_a_chunk_that_shrank_inline_preserves_readable_members() {
    let partition =
        crate::durability::native_region_fixture::hub_partition(2, 20_000, (1, 7, 40), 1..2);
    let sealed = seal_region_chunks(&partition, &mut |_, _| Ok::<(), ()>(())).unwrap();
    let base: Source = Arc::new(Members(sealed.members.into_iter().collect()));
    let accountant = chunk_accountant();
    let pool = (&accountant, ResidencyPoolKind::Head);
    assert!(sealed.placement.chunks[0]
        .1
        .continuation_directory_locator()
        .is_some());

    let (relation_kind, relation) = partition
        .adjacency
        .get(0)
        .unwrap()
        .kind_memberships(AdjacencyKindBasis::Current)
        .next()
        .unwrap();
    let shrink_adjacency = SlotEdit {
        head: entity_head_version(&partition.entity_arena, 0).unwrap(),
        adjacency: Some(vec![AdjacencyEdge {
            relation_kind,
            relation,
        }]),
    };
    let (inline, added) = reseal(
        &sealed.placement,
        &base,
        pool,
        [BTreeMap::from([(0, shrink_adjacency)]), BTreeMap::new()],
        None,
        LIMIT,
    )
    .unwrap();
    let inline_layer = publish_chunk_members(&base, &inline, None, added);
    let inline_binding = &inline.chunks[0].1;
    assert!(inline_binding.continuation_directory_locator().is_none());
    let retired_head = inline_binding.head_locator();
    assert!(matches!(
        base.read_member(retired_head, LIMIT),
        Err(Cause::MissingMember)
    ));

    let mut edited_head = entity_head_version(&partition.entity_arena, 1)
        .unwrap()
        .unwrap();
    edited_head.payload.push(1);
    let source: Source = inline_layer.clone();
    let (edited, added) = reseal(
        &inline,
        &source,
        pool,
        [
            BTreeMap::from([(
                1,
                SlotEdit {
                    head: Some(edited_head),
                    adjacency: None,
                },
            )]),
            BTreeMap::new(),
        ],
        Some(&inline_layer),
        LIMIT,
    )
    .unwrap();
    let edited_layer = publish_chunk_members(&base, &edited, Some(&inline_layer), added);
    drop(source);
    drop(inline_layer);
    let edited_source: Source = edited_layer;
    assert!(!edited.members.contains(&retired_head));
    assert_eq!(
        reachable(&edited, &edited_source, &accountant),
        edited.members.iter().copied().collect(),
    );
    edited_source
        .retain_members(&edited.members)
        .expect("the durable base can retain every dependency");
    assert!(edited_source.read_member(retired_head, LIMIT).is_err());
    for &member in &edited.members {
        let bytes = edited_source.read_member(member, LIMIT).unwrap();
        assert_eq!(bytes.len() as u64, member.length);
    }
}
