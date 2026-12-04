//! Resealing the chunks a local edit touches. A touched chunk's
//! canonical meaning is read back from its own members, the edited slots'
//! heads are replaced (and created slots added) from the resealed pages, and
//! the single producer owner seals it again; every untouched chunk keeps its
//! entry and binding. Region chunks carry heads and current adjacency only,
//! so a resealed chunk matches what a whole recapture would seal.
pub(super) use super::chunk_recipe::Collect;
use super::chunk_recipe::{inline_chunk, ChunkRecipe};
use super::page_edit::EditedPage;
use super::source::OverlayMember;
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionMutationJournal;
use worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::{
    read_chunk_canonical, ChunkResidency, SlotSelection,
};
use worth_relational_storage::internal_port::storage::residency::chunked::cold_member_port::{
    ColdMemberSource, CollectedMembers,
};
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::region_placement::{
    RegionChunkPlacement, REGION_CHUNK_LAYOUT,
};
use worth_relational_storage::internal_port::storage::residency::chunked::region_projection::{
    entity_head_version, relation_head_version,
};
use worth_relational_storage::internal_port::storage::residency::chunked::semantic_entry::root_semantic_merkle;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_projection::{
    AdjacencyEdge, SlotVersion,
};
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::{
    fixed_partition, SlotDomain,
};
use worth_relational_storage::internal_port::storage::residency::working_set::{
    ResidencyPoolKind, WorkingSetAccountant,
};

pub(super) type Source = Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>;
pub(super) type Locator =
    worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;

#[derive(Debug, Clone)]
pub(super) struct SlotEdit {
    pub(super) head: Option<SlotVersion>,
    pub(super) adjacency: Option<Vec<AdjacencyEdge>>,
}

pub(super) type ChunkEdits = [BTreeMap<u64, SlotEdit>; 2];

pub(super) fn edited_slots(
    pages: &[EditedPage],
    journal: &PartitionMutationJournal,
) -> Result<ChunkEdits, Cause> {
    let mut edits = ChunkEdits::default();
    for page in pages {
        let partition = &page.partition;
        match page.reference.domain {
            SlotDomain::Entity => {
                for slot in partition.entity_arena.occupied_slots_iter() {
                    if !(journal.entity_slots.contains(&slot)
                        || journal.adjacency_slots.contains(&slot))
                    {
                        continue;
                    }
                    let adjacency = journal.adjacency_slots.contains(&slot).then(|| {
                        partition
                            .adjacency
                            .get(slot)
                            .into_iter()
                            .flat_map(|set| set.kind_memberships(AdjacencyKindBasis::Current))
                            .map(|(relation_kind, relation)| AdjacencyEdge {
                                relation_kind,
                                relation,
                            })
                            .collect()
                    });
                    edits[0].insert(
                        slot as u64,
                        SlotEdit {
                            head: entity_head_version(&partition.entity_arena, slot as u64)?,
                            adjacency,
                        },
                    );
                }
            }
            SlotDomain::Relation => {
                for slot in partition.relation_arena.occupied_slots_iter() {
                    if journal.relation_slots.contains(&slot) {
                        edits[1].insert(
                            slot as u64,
                            SlotEdit {
                                head: relation_head_version(
                                    &partition.relation_arena,
                                    slot as u64,
                                )?,
                                adjacency: None,
                            },
                        );
                    }
                }
            }
        }
    }
    Ok(edits)
}

/// `placement` with the edited slots' `heads`, and the members its new
/// chunks add.
pub(super) fn reseal(
    placement: &RegionChunkPlacement,
    source: &Source,
    pool: (&Arc<WorkingSetAccountant>, ResidencyPoolKind),
    edits: ChunkEdits,
    previous: Option<&super::source::LayeredColdSource>,
    limit: u64,
) -> Result<(RegionChunkPlacement, Vec<(Locator, OverlayMember)>), Cause> {
    let residency = ChunkResidency::new(pool.0, pool.1);
    let member_source = ColdMemberSource::new(source.clone(), limit);
    let mut pass = Reseal {
        placement,
        source,
        residency: &residency,
        member_source: &member_source,
        previous,
        limit,
        added: Vec::new(),
        replaced: Default::default(),
        chunks: Vec::new(),
    };
    let [entities, relations] = edits;
    let entity_domain = pass.domain(SlotDomain::Entity, placement.entity_domain, entities)?;
    let relation_domain =
        pass.domain(SlotDomain::Relation, placement.relation_domain, relations)?;
    let Reseal {
        chunks,
        mut added,
        replaced,
        ..
    } = pass;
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
        entity_domain,
        relation_domain,
        root_semantic_merkle: root_semantic_merkle(&entries),
        chunks,
        members: members.into_iter().collect(),
    };
    resealed.admit().map_err(|_| Cause::IntegrityMismatch)?;
    Ok((resealed, added))
}

struct Reseal<'a> {
    placement: &'a RegionChunkPlacement,
    source: &'a Source,
    residency: &'a ChunkResidency,
    member_source: &'a ColdMemberSource,
    previous: Option<&'a super::source::LayeredColdSource>,
    limit: u64,
    added: Vec<(Locator, OverlayMember)>,
    replaced: std::collections::BTreeSet<Locator>,
    chunks: Vec<(
        worth_relational_storage::internal_port::storage::residency::chunked::semantic_entry::ChunkSemanticEntry,
        worth_relational_storage::internal_port::storage::residency::chunked::locator_binding::ChunkLocatorBinding,
    )>,
}

impl Reseal<'_> {
    fn domain(
        &mut self,
        domain: SlotDomain,
        before: u64,
        edits: BTreeMap<u64, SlotEdit>,
    ) -> Result<u64, Cause> {
        let highest = edits.keys().next_back().map_or(0, |slot| slot + 1);
        let domain_slots = before.max(highest);
        for range in fixed_partition(domain_slots, REGION_CHUNK_LAYOUT.chunk_slots) {
            let old = self.placement.chunks.iter().find(|(entry, _)| {
                entry.domain() == domain
                    && entry.slot_range().start_slot_inclusive() == range.start_slot_inclusive()
            });
            let changed = edits.range(range.start_slot_inclusive()..range.end_slot_exclusive());
            let touched = changed.clone().next().is_some();
            if let Some(old) = old.filter(|(entry, _)| !touched && entry.slot_range() == range) {
                self.chunks.push(old.clone());
                continue;
            }
            // A base chunk that is itself a recipe composes: the new recipe still
            // rebuilds from the durable chunk the earlier one did.
            let previous_member = old.and_then(|(_, binding)| {
                let previous = self.previous?;
                previous
                    .entry(binding.head_locator())
                    .or_else(|| previous.entry(binding.history_locator()))
            });
            let earlier = previous_member.as_ref().and_then(|member| match member {
                OverlayMember::Derived(recipe) => recipe
                    .as_any()
                    .downcast_ref::<ChunkRecipe>()
                    .map(|recipe| (recipe.old, recipe.edits.clone())),
                OverlayMember::Bytes(_) => None,
            });
            // A materialized predecessor lives in the retiring overlay.
            // A successor recipe can only carry a durable member binding.
            let materialized_predecessor = previous_member.is_some() && earlier.is_none();
            let (old_binding, mut recipe_edits) =
                earlier.unwrap_or_else(|| (old.map(|(_, binding)| *binding), BTreeMap::new()));
            for (&slot, edit) in changed {
                let mut edit = edit.clone();
                if edit.adjacency.is_none() {
                    edit.adjacency = recipe_edits.remove(&slot).and_then(|prior| prior.adjacency);
                }
                recipe_edits.insert(slot, edit);
            }
            let recipe = ChunkRecipe {
                range,
                domain,
                domain_slots,
                old: old_binding,
                edits: recipe_edits,
            };
            if let Some((_, binding)) = old {
                self.replaced
                    .extend([binding.head_locator(), binding.history_locator()]);
            }
            let spilled =
                old.is_some_and(|(_, binding)| binding.continuation_directory_locator().is_some());
            let mut canonical = Collect::default();
            if spilled && let Some((_, binding)) = old {
                // Reading every slot reaches every continuation directory page and
                // continuation page the replaced chunk owns; all of them retire.
                let reached = Reached(self.member_source, Default::default());
                read_chunk_canonical(self.residency, &reached, domain, binding, SlotSelection::All, &mut canonical)
                .map_err(|error| match error {
                    worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::ChunkReadError::Member(cause) => cause,
                    worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::ChunkReadError::Visitor(never) => match never {},
                })?;
                self.replaced.extend(reached.1.into_inner());
            } else if let Some(binding) = &recipe.old {
                // An inline chunk is read from its head and history members.
                inline_chunk(self.source, domain, binding, self.limit, &mut canonical)?;
            }
            let mut sink = CollectedMembers::default();
            let sealed = recipe.seal(canonical, &mut sink)?;
            let materialize_bytes = spilled
                || materialized_predecessor
                || sealed.binding.continuation_directory_locator().is_some();
            let recipe = (!materialize_bytes).then(|| Arc::new(recipe));
            self.added
                .extend(sink.members.into_iter().map(|(locator, bytes)| {
                    let member = match &recipe {
                        Some(recipe) => OverlayMember::Derived(recipe.clone()),
                        None => OverlayMember::Bytes(Arc::new(bytes.into_boxed_slice())),
                    };
                    (locator, member)
                }));
            self.chunks.push((sealed.semantic, sealed.binding));
        }
        Ok(domain_slots)
    }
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
