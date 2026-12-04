//! Deterministic reconstruction of one unspilled chunk from its durable base and slot edits.
use super::chunk_reseal::{Locator, SlotEdit, Source};
use super::source::DerivedMember;
use super::*;
use std::collections::BTreeMap;
use worth_relational_storage::internal_port::storage::residency::chunked::{
    chunk_summary::ClaimedChunkSummaries,
    cold_member_port::CollectedMembers,
    region_placement::REGION_CHUNK_LAYOUT,
    region_projection::seal_refusal_cause,
    sealing::{seal_chunk_image, ChunkSealRequest},
    slot_projection::{AdjacencyEdge, CanonicalChunkVisitor, SlotProjection, SlotVersion},
    slot_range::SlotDomain,
};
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

/// The canonical meaning of an unspilled chunk from its two members.
pub(super) fn inline_chunk(
    source: &Source,
    domain: SlotDomain,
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
    head.admit_for(domain, binding.slot_range())?;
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
pub(super) struct ChunkRecipe {
    pub(super) range: worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotRange,
    pub(super) domain_slots: u64,
    pub(super) old: Option<worth_relational_storage::internal_port::storage::residency::chunked::locator_binding::ChunkLocatorBinding>,
    pub(super) domain: SlotDomain,
    pub(super) edits: BTreeMap<u64, SlotEdit>,
}

impl ChunkRecipe {
    /// Seals `canonical` (the base chunk's meaning) with this recipe's heads.
    pub(super) fn seal(
        &self,
        mut canonical: Collect,
        sink: &mut CollectedMembers,
    ) -> Result<
        worth_relational_storage::internal_port::storage::residency::chunked::sealing::SealedChunk,
        Cause,
    > {
        for (slot, edit) in &self.edits {
            let slot = canonical.0.entry(*slot).or_default();
            slot.head = edit.head.clone();
            if let Some(edges) = &edit.adjacency {
                slot.adjacency.clone_from(edges);
            }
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
                domain: self.domain,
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
                self.domain,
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
            + self.edits.len() * (16 + std::mem::size_of::<SlotEdit>())
            + self
                .edits
                .values()
                .map(|edit| {
                    edit.head.as_ref().map_or(0, |head| head.payload.capacity())
                        + edit.adjacency.as_ref().map_or(0, |edges| {
                            edges.capacity() * std::mem::size_of::<AdjacencyEdge>()
                        })
                })
                .sum::<usize>()) as u64
    }
}
