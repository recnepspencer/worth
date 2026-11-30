//! Head page content summaries of the canonical region commitment.
//!
//! Every index of a [`PartitionContentCommitment`] is keyed by slot (or by
//! bitset word, two pages per word), so each aligned head page owns exactly
//! one subtree per index and one half of each of its words. A page's summary
//! is read off a whole commitment at capture, recomputed from the page alone
//! when a local edit reseals it, and the roster of summaries composes back to
//! the region digest without reading any page.
use super::records::{arena_digest, RecordContentIndex};
use super::{
    hash_value, partition_digest, PartitionContentCommitment, PartitionContentDigestError,
    ReconstructionLane,
};
use crate::storage::data::region_head_pages::{
    page_half, RegionHeadPageRoster, RegionPageContent, HEAD_PAGE_SPAN_BITS,
};
use crate::storage::overlay::PartitionState;
use crate::storage::partition::DenseSlotBitSet;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::substrate::digest_index::aligned::AlignedSubtree;
use crate::storage::substrate::{DigestIndex, HistoryAppendFrontier};
use std::collections::BTreeMap;

impl PartitionContentCommitment {
    /// The summary of page `(domain, first_slot)` read off this commitment,
    /// with the page's bitset half-words.
    pub fn page_content(
        &self,
        domain: SlotDomain,
        first_slot: u64,
        live: u32,
        reclaimable: u32,
    ) -> Result<RegionPageContent, PartitionContentDigestError> {
        let subtree = |index: &DigestIndex| index.aligned_subtree(first_slot, HEAD_PAGE_SPAN_BITS);
        Ok(match domain {
            SlotDomain::Entity => RegionPageContent {
                records: subtree(self.entities.records_index())?,
                adjacency: subtree(self.adjacency.slots_index())?,
                reverse_adjacency: subtree(self.reverse_adjacency.slots_index())?,
                live,
                reclaimable,
            },
            SlotDomain::Relation => RegionPageContent {
                records: subtree(self.relations.records_index())?,
                adjacency: None,
                reverse_adjacency: None,
                live,
                reclaimable,
            },
        })
    }

    /// The summary of one decoded head page from its own rows alone:
    /// `partition` holds exactly that page, `physical[i]` is the producer's
    /// physical row of its i-th row and `frontiers` its rows' history frontiers.
    #[allow(clippy::too_many_arguments, reason = "one page's complete content")]
    pub fn page_content_of(
        lane: &ReconstructionLane<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        partition: &PartitionState,
        domain: SlotDomain,
        first_slot: u64,
        physical: &[u64],
        frontiers: &[(u64, HistoryAppendFrontier)],
        symbols: &dyn crate::symbols::data::SymbolTextLookup,
    ) -> Result<RegionPageContent, PartitionContentDigestError> {
        lane.recover(execution, |lane, work| {
            let (entities, relations) = match domain {
                SlotDomain::Entity => (frontiers, &[][..]),
                SlotDomain::Relation => (&[][..], frontiers),
            };
            let seed = Self {
                entities: RecordContentIndex::from_history_frontiers(
                    lane,
                    work,
                    Some(execution),
                    entities,
                    &partition.entity_arena,
                )?,
                relations: RecordContentIndex::from_history_frontiers(
                    lane,
                    work,
                    Some(execution),
                    relations,
                    &partition.relation_arena,
                )?,
                ..Self::default()
            };
            let (commitment, _) = Self::capture_seeded(
                lane,
                work,
                Some(execution),
                partition,
                symbols,
                seed,
                Some(physical),
            )?;
            let arena_bits = match domain {
                SlotDomain::Entity => (&partition.entity_arena.live_bitset, &partition.entity_arena.reclaimable_bitset),
                SlotDomain::Relation => (&partition.relation_arena.live_bitset, &partition.relation_arena.reclaimable_bitset),
            };
            commitment.page_content(
                domain,
                first_slot,
                half_of(arena_bits.0, first_slot),
                half_of(arena_bits.1, first_slot),
            )
        })
    }
}

/// The page's half of its bitset word.
pub fn half_of(bits: &DenseSlotBitSet, first_slot: u64) -> u32 {
    let word = first_slot / 64;
    bits.sparse_words()
        .into_iter()
        .find(|(index, _)| *index == word)
        .map_or(0, |(_, value)| page_half(value, first_slot))
}

/// The region digest a roster's page summaries compose to, read-free and
/// without a reconstruction lane (nothing is rebuilt; only roots compose).
pub fn roster_digest(
    partition_id: crate::identity::data::PartitionId,
    roster: &RegionHeadPageRoster,
) -> Result<[u8; 32], PartitionContentDigestError> {
    let mut subtrees: [Vec<AlignedSubtree>; 4] = Default::default();
    let mut words: [BTreeMap<u64, u64>; 4] = Default::default();
    for page in &roster.pages {
        let content = &page.content;
        let (records, bits) = match page.domain {
            SlotDomain::Entity => (0, 0),
            SlotDomain::Relation => (1, 2),
        };
        subtrees[records].extend(content.records);
        subtrees[2].extend(content.adjacency);
        subtrees[3].extend(content.reverse_adjacency);
        for (offset, half) in [(0, content.live), (1, content.reclaimable)] {
            *words[bits + offset].entry(page.first_slot / 64).or_default() |=
                u64::from(half) << (page.first_slot % 64);
        }
    }
    let word_root = |words: &BTreeMap<u64, u64>, domain: &[u8]| {
        let leaves = words
            .iter()
            .filter(|(_, value)| **value != 0)
            .map(|(word, value)| Ok(AlignedSubtree::leaf(*word, hash_value(domain, value)?)))
            .collect::<Result<Vec<_>, PartitionContentDigestError>>()?;
        Ok::<_, PartitionContentDigestError>(DigestIndex::compose_aligned(&leaves))
    };
    let entities = arena_digest(
        DigestIndex::compose_aligned(&subtrees[0]),
        word_root(&words[0], b"live-word")?,
        word_root(&words[1], b"reclaimable-word")?,
    );
    let relations = arena_digest(
        DigestIndex::compose_aligned(&subtrees[1]),
        word_root(&words[2], b"live-word")?,
        word_root(&words[3], b"reclaimable-word")?,
    );
    Ok(partition_digest(
        partition_id,
        [
            entities,
            relations,
            DigestIndex::compose_aligned(&subtrees[2]),
            DigestIndex::compose_aligned(&subtrees[3]),
        ],
    ))
}
