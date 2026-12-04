//! Successive sparse edits of a spilled entity chunk (the hub of a
//! high-fanout region) and an inline one: each resealed placement names
//! exactly the members its chunks reach, so a replaced chunk's continuation
//! directory and pages never linger, and each edit's members take over the
//! previous edit's overlay entries, so repeated edits keep a constant charge.
use super::chunk_reseal::{reseal, Collect, Reached};
use super::source::{LayeredColdSource, OverlayMember};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_relational_contracts::internal_port::config::data::residency_budget::ResidencyBudget;
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource;
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator as Locator;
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
use worth_relational_storage::internal_port::storage::residency::layered_region::OverlayCustody as _;
use worth_relational_storage::internal_port::storage::residency::working_set::{
    ResidencyPoolKind, WorkingSetAccountant,
};

const LIMIT: u64 = 1 << 24;

/// The sealed members alone: the durable base the first edit reads.
#[derive(Debug)]
struct Members(BTreeMap<Locator, Vec<u8>>);

impl RelationalDurableColdSource for Members {
    fn retain_members(
        &self,
        _: &[Locator],
    ) -> Result<
        worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberCustody,
        Cause,
    > {
        Err(Cause::SourceUnavailable)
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
    let accountant = WorkingSetAccountant::new(ResidencyBudget {
        head_working_set_bytes: 64 << 20,
        historical_working_set_bytes: 64 << 20,
        max_in_flight_fill_bytes: 64 << 20,
        streaming_window_bytes: 4096,
    });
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
                    super::chunk_reseal::SlotEdit {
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
        // The layered source a publication builds: still-named entries of
        // the previous overlay, then this edit's members, over the base.
        let mut overlay = BTreeMap::<Locator, OverlayMember>::new();
        for member in &resealed.members {
            if let Some(entry) = previous.as_ref().and_then(|layer| layer.entry(*member)) {
                overlay.insert(*member, entry);
            }
        }
        overlay.extend(added);
        let layered = LayeredColdSource::new(base.clone(), overlay);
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
