//! Resealing the entity chunks a local edit touches. A touched chunk's
//! canonical meaning is read back from its own members, the edited slots'
//! heads are replaced (and created slots added) from the resealed pages, and
//! the single producer owner seals it again; every untouched chunk keeps its
//! entry and binding. Region chunks carry heads and current adjacency only,
//! so a resealed chunk matches what a whole recapture would seal.
use super::page_edit::EditedPage;
use super::source::{DerivedMember, OverlayMember};
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::{
    read_chunk_canonical, ChunkResidency, SlotSelection,
};
use worth_relational_storage::internal_port::storage::residency::chunked::chunk_summary::ClaimedChunkSummaries;
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::{
    ColdMemberSource, CollectedMembers,
};
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::region_placement::{
    RegionChunkPlacement, REGION_CHUNK_LAYOUT,
};
use worth_relational_storage::internal_port::storage::residency::chunked::region_projection::{
    entity_head_version, seal_refusal_cause,
};
use worth_relational_storage::internal_port::storage::residency::chunked::sealing::{
    seal_chunk_image, ChunkSealRequest,
};
use worth_relational_storage::internal_port::storage::residency::chunked::semantic_entry::root_semantic_merkle;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_projection::{
    AdjacencyEdge, CanonicalChunkVisitor, SlotProjection, SlotVersion,
};
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::{
    fixed_partition, SlotDomain,
};
use worth_relational_storage::internal_port::storage::residency::working_set::{
    ResidencyPoolKind, WorkingSetAccountant,
};

type Source = Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>;
type Locator =
    worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;

/// One slot's canonical meaning as the chunk reader visits it.
#[derive(Default)]
struct CanonicalSlot {
    head: Option<SlotVersion>,
    history: Vec<SlotVersion>,
    adjacency: Vec<AdjacencyEdge>,
}

#[derive(Default)]
pub(super) struct Collect(BTreeMap<u64, CanonicalSlot>, Option<u64>);

impl CanonicalChunkVisitor for Collect {
    type Error = std::convert::Infallible;
    fn slot_begin(&mut self, slot: u64, head: Option<&SlotVersion>) -> Result<(), Self::Error> {
        self.0.entry(slot).or_default().head = head.cloned();
        self.1 = Some(slot);
        Ok(())
    }
    fn history_version(&mut self, version: &SlotVersion) -> Result<(), Self::Error> {
        if let Some(slot) = self.1 {
            self.0
                .entry(slot)
                .or_default()
                .history
                .push(version.clone());
        }
        Ok(())
    }
    fn adjacency_edge(&mut self, edge: &AdjacencyEdge) -> Result<(), Self::Error> {
        if let Some(slot) = self.1 {
            self.0.entry(slot).or_default().adjacency.push(*edge);
        }
        Ok(())
    }
    fn slot_end(&mut self) -> Result<(), Self::Error> {
        self.1 = None;
        Ok(())
    }
}

/// The head of every entity slot `pages` hold after their edits.
pub(super) fn edited_heads(
    pages: &[EditedPage],
) -> Result<BTreeMap<u64, Option<SlotVersion>>, Cause> {
    let mut heads = BTreeMap::new();
    for page in pages {
        for slot in page.partition.entity_arena.occupied_slots_iter() {
            heads.insert(
                slot as u64,
                entity_head_version(&page.partition.entity_arena, slot as u64)?,
            );
        }
    }
    Ok(heads)
}

/// `placement` with the edited slots' `heads`, and the members its new
/// chunks add.
pub(super) fn reseal(
    placement: &RegionChunkPlacement,
    source: &Source,
    pool: (&Arc<WorkingSetAccountant>, ResidencyPoolKind),
    heads: BTreeMap<u64, Option<SlotVersion>>,
    previous: Option<&super::source::LayeredColdSource>,
    limit: u64,
) -> Result<(RegionChunkPlacement, Vec<(Locator, OverlayMember)>), Cause> {
    let highest = heads.keys().next_back().map_or(0, |slot| slot + 1);
    let domain = placement.entity_domain.max(highest);
    let residency = ChunkResidency::new(pool.0, pool.1);
    let member_source = ColdMemberSource::new(source.clone(), limit);
    let mut added = Vec::<(Locator, OverlayMember)>::new();
    let mut replaced = std::collections::BTreeSet::new();
    let mut chunks = Vec::new();
    for range in fixed_partition(domain, REGION_CHUNK_LAYOUT.chunk_slots) {
        let old = placement.chunks.iter().find(|(entry, _)| {
            entry.domain() == SlotDomain::Entity
                && entry.slot_range().start_slot_inclusive() == range.start_slot_inclusive()
        });
        let touched = heads.keys().any(|slot| range.contains(*slot));
        if let Some(old) = old.filter(|(entry, _)| !touched && entry.slot_range() == range) {
            chunks.push(old.clone());
            continue;
        }
        // A base chunk that is itself a recipe composes: the new recipe still
        // rebuilds from the durable chunk the earlier one did.
        let earlier = old
            .and_then(|(_, binding)| previous?.entry(binding.head_locator()))
            .and_then(|member| match member {
                OverlayMember::Derived(recipe) => recipe
                    .as_any()
                    .downcast_ref::<ChunkRecipe>()
                    .map(|recipe| (recipe.old, recipe.heads.clone())),
                OverlayMember::Bytes(_) => None,
            });
        let mut recipe_heads = earlier
            .as_ref()
            .map(|(_, heads)| heads.clone())
            .unwrap_or_default();
        recipe_heads.extend(
            heads
                .range(range.start_slot_inclusive()..range.end_slot_exclusive())
                .map(|(slot, head)| (*slot, head.clone())),
        );
        let recipe = ChunkRecipe {
            range,
            domain_slots: domain,
            old: earlier.map_or_else(|| old.map(|(_, binding)| *binding), |(old, _)| old),
            heads: recipe_heads,
        };
        if let Some((_, binding)) = old {
            replaced.extend([binding.head_locator(), binding.history_locator()]);
        }
        let spilled =
            old.is_some_and(|(_, binding)| binding.continuation_directory_locator().is_some());
        let mut canonical = Collect::default();
        if spilled && let Some((_, binding)) = old {
            // Reading every slot reaches every continuation directory page and
            // continuation page the replaced chunk owns; all of them retire.
            let reached = Reached(&member_source, Default::default());
            read_chunk_canonical(&residency, &reached, SlotDomain::Entity, binding, SlotSelection::All, &mut canonical)
                .map_err(|error| match error {
                    worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::ChunkReadError::Member(cause) => cause,
                    worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::ChunkReadError::Visitor(never) => match never {},
                })?;
            replaced.extend(reached.1.into_inner());
        } else if let Some(binding) = &recipe.old {
            // An unspilled chunk is its head and history members alone; its
            // reseal reruns from them, so the overlay keeps only the recipe.
            inline_chunk(source, binding, limit, &mut canonical)?;
        }
        let mut sink = CollectedMembers::default();
        let sealed = recipe.seal(canonical, &mut sink)?;
        let recipe = Arc::new(recipe);
        added.extend(sink.members.into_iter().map(|(locator, bytes)| {
            let member = match spilled {
                true => OverlayMember::Bytes(Arc::new(bytes.into_boxed_slice())),
                false => OverlayMember::Derived(recipe.clone()),
            };
            (locator, member)
        }));
        chunks.push((sealed.semantic, sealed.binding));
    }
    chunks.extend(
        placement
            .chunks
            .iter()
            .filter(|(entry, _)| entry.domain() == SlotDomain::Relation)
            .cloned(),
    );
    let entries = chunks
        .iter()
        .map(|(entry, _)| entry.clone())
        .collect::<Vec<_>>();
    let mut members = placement
        .members
        .iter()
        .copied()
        .filter(|member| !replaced.contains(member))
        .collect::<std::collections::BTreeSet<_>>();
    members.extend(added.iter().map(|(locator, _)| *locator));
    // A reproduced durable member stays with the base; one the previous
    // overlay held takes its new entry, so the earlier recipe is dropped.
    let durable = placement
        .members
        .iter()
        .copied()
        .filter(|member| previous.is_none_or(|previous| previous.entry(*member).is_none()))
        .collect::<std::collections::BTreeSet<_>>();
    added.retain(|(locator, _)| !durable.contains(locator));
    let resealed = RegionChunkPlacement {
        entity_domain: domain,
        relation_domain: placement.relation_domain,
        root_semantic_merkle: root_semantic_merkle(&entries),
        chunks,
        members: members.into_iter().collect(),
    };
    resealed.admit().map_err(|_| Cause::IntegrityMismatch)?;
    Ok((resealed, added))
}

/// A member source that records every member a read reaches.
pub(super) struct Reached<'a>(
    pub(super) &'a ColdMemberSource,
    pub(super) std::cell::RefCell<std::collections::BTreeSet<Locator>>,
);

impl ChunkMemberSource for Reached<'_> {
    fn read_range(&self, member: Locator, offset: u64, target: &mut [u8]) -> Result<usize, Cause> {
        self.1.borrow_mut().insert(member);
        self.0.read_range(member, offset, target)
    }
}

/// The canonical meaning of an unspilled chunk from its two members.
fn inline_chunk(
    source: &Source,
    binding: &worth_relational_storage::internal_port::storage::residency::chunked::locator_binding::ChunkLocatorBinding,
    limit: u64,
    canonical: &mut Collect,
) -> Result<(), Cause> {
    use worth_relational_storage::internal_port::storage::residency::chunked::chunk_images::{
        ChunkHeadImage, ChunkHistoryImage,
    };
    use worth_relational_storage::internal_port::storage::residency::chunked::page_cache::ResidentPage;
    let head_bytes = source.read_member(binding.head_locator(), limit)?;
    let head = ChunkHeadImage::decode(&head_bytes, binding.head_locator())?;
    head.admit_for(SlotDomain::Entity, binding.slot_range())?;
    let history_bytes = source.read_member(binding.history_locator(), limit)?;
    let history = ChunkHistoryImage::decode(&history_bytes, binding.history_locator())?;
    history.admit_for(&head)?;
    for slot in head.slots {
        let meaning = canonical.0.entry(slot.slot).or_default();
        meaning.head = slot.head;
        meaning.history = history.slot_versions(slot.slot).cloned().collect();
        meaning.adjacency = slot.adjacency;
    }
    Ok(())
}
/// One resealed unspilled chunk: its range, the base chunk it rebuilds and
/// the edited slots' new heads. Resealing is deterministic, so the recipe
/// stands for every member it seals.
#[derive(Debug)]
struct ChunkRecipe {
    range: worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotRange,
    domain_slots: u64,
    old: Option<worth_relational_storage::internal_port::storage::residency::chunked::locator_binding::ChunkLocatorBinding>,
    heads: BTreeMap<u64, Option<SlotVersion>>,
}

impl ChunkRecipe {
    /// Seals `canonical` (the base chunk's meaning) with this recipe's heads.
    fn seal(
        &self,
        mut canonical: Collect,
        sink: &mut CollectedMembers,
    ) -> Result<
        worth_relational_storage::internal_port::storage::residency::chunked::sealing::SealedChunk,
        Cause,
    > {
        for (slot, head) in &self.heads {
            canonical.0.entry(*slot).or_default().head = head.clone();
        }
        let claimed = ClaimedChunkSummaries::from_kinds(
            canonical
                .0
                .values()
                .filter_map(|slot| slot.head.as_ref())
                .map(|head| head.kind),
            canonical
                .0
                .values()
                .flat_map(|slot| &slot.adjacency)
                .map(|edge| edge.relation_kind),
            canonical
                .0
                .values()
                .flat_map(|slot| &slot.history)
                .map(|version| version.kind),
        );
        let projections = canonical
            .0
            .into_iter()
            .map(|(slot, meaning)| SlotProjection {
                slot,
                head: meaning.head,
                history: Box::new(meaning.history.into_iter()),
                adjacency: Box::new(meaning.adjacency.into_iter()),
            });
        seal_chunk_image(
            ChunkSealRequest {
                layout: REGION_CHUNK_LAYOUT,
                domain: SlotDomain::Entity,
                domain_slots: self.domain_slots,
                slot_range: self.range,
                slots: Box::new(projections),
                claimed: Some(claimed),
            },
            sink,
        )
        .map_err(seal_refusal_cause)
    }
}

impl DerivedMember for ChunkRecipe {
    fn materialize(&self, base: &Source, locator: Locator) -> Result<Vec<u8>, Cause> {
        let mut canonical = Collect::default();
        if let Some(binding) = &self.old {
            inline_chunk(
                base,
                binding,
                locator
                    .length
                    .max(binding.head_locator().length)
                    .max(binding.history_locator().length),
                &mut canonical,
            )?;
        }
        let mut sink = CollectedMembers::default();
        self.seal(canonical, &mut sink)?;
        sink.members
            .into_iter()
            .find(|(sealed, _)| *sealed == locator)
            .map(|(_, bytes)| bytes)
            .ok_or(Cause::IntegrityMismatch)
    }
    fn bases(&self) -> Vec<Locator> {
        self.old
            .iter()
            .flat_map(|binding| [binding.head_locator(), binding.history_locator()])
            .collect()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn resident_bytes(&self) -> u64 {
        (std::mem::size_of::<Self>()
            + self.heads.len() * (16 + std::mem::size_of::<Option<SlotVersion>>() + 40))
            as u64
    }
}
