//! The per-slot head facts a `REG10` page carries for its own range.
//!
//! History frontiers, adjacency kind memberships and kind-projection
//! fragments all name slots, so each lives in the page holding its slot and
//! the summary member stays the size of its roster. `split_facts` moves them
//! out of a captured head image; `merge_facts` is its exact inverse.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{page_start, RegionHeadPage, HEAD_PAGE_SLOTS};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::partition::RegionRelationProjection;
use crate::storage::residency::chunked::slot_range::SlotDomain;
use crate::storage::residency::region_image::{RegionAdjacencyKinds, RegionHeadImage};
use crate::storage::substrate::HistoryAppendFrontier;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadPageSlotFacts {
    pub frontiers: Vec<(u64, HistoryAppendFrontier)>,
    pub adjacency_kinds: Vec<RegionAdjacencyKinds>,
    pub reverse_adjacency_kinds: Vec<RegionAdjacencyKinds>,
    /// Each projection restricted to this page's slots.
    pub kind_projection: Vec<RegionRelationProjection>,
    pub history_kind_projection: Vec<RegionRelationProjection>,
}

/// Moves every per-slot fact of `head` into the page holding its slot.
/// `pages` ascend by `(domain, first_slot)`; a fact whose page is missing is
/// damage, since every such slot holds a row or an adjacency entry.
pub fn split_facts(head: &mut RegionHeadImage, pages: &mut [RegionHeadPage]) -> Result<(), Cause> {
    let (entities, relations) = head.history_frontiers.take_arenas();
    for (domain, frontiers) in [
        (SlotDomain::Entity, entities),
        (SlotDomain::Relation, relations),
    ] {
        for (slot, frontier) in frontiers {
            facts_of(pages, domain, slot)?
                .frontiers
                .push((slot, frontier));
        }
    }
    for entry in std::mem::take(&mut head.adjacency_kinds) {
        facts_of(pages, SlotDomain::Entity, entry.slot)?
            .adjacency_kinds
            .push(entry);
    }
    for entry in std::mem::take(&mut head.reverse_adjacency_kinds) {
        facts_of(pages, SlotDomain::Entity, entry.slot)?
            .reverse_adjacency_kinds
            .push(entry);
    }
    for (projections, history) in [
        (std::mem::take(&mut head.kind_projection), false),
        (std::mem::take(&mut head.history_kind_projection), true),
    ] {
        for projection in projections {
            let mut fragments = BTreeMap::<u64, RegionRelationProjection>::new();
            for (incoming, slots) in [(false, &projection.outgoing), (true, &projection.incoming)] {
                for &slot in slots {
                    let fragment = fragments.entry(page_start(slot as u64)).or_insert_with(|| {
                        RegionRelationProjection {
                            relation: projection.relation,
                            kind: projection.kind,
                            outgoing: Default::default(),
                            incoming: Default::default(),
                        }
                    });
                    if incoming {
                        fragment.incoming.insert(slot);
                    } else {
                        fragment.outgoing.insert(slot);
                    }
                }
            }
            for (first_slot, fragment) in fragments {
                let facts = facts_of(pages, SlotDomain::Entity, first_slot)?;
                if history {
                    facts.history_kind_projection.push(fragment);
                } else {
                    facts.kind_projection.push(fragment);
                }
            }
        }
    }
    Ok(())
}

/// The facts of `facts` that name `slot`: one decoded row's share of a page.
pub fn facts_of_slot(facts: &HeadPageSlotFacts, slot: u64) -> HeadPageSlotFacts {
    let kinds = |entries: &[RegionAdjacencyKinds]| {
        entries
            .iter()
            .filter(|entry| entry.slot == slot)
            .cloned()
            .collect()
    };
    let fragments = |projections: &[RegionRelationProjection]| {
        let mut kept = Vec::new();
        for projection in projections {
            let mut fragment = projection.clone();
            fragment.outgoing.retain(|other| *other as u64 == slot);
            fragment.incoming.retain(|other| *other as u64 == slot);
            if !(fragment.outgoing.is_empty() && fragment.incoming.is_empty()) {
                kept.push(fragment);
            }
        }
        kept
    };
    HeadPageSlotFacts {
        frontiers: facts
            .frontiers
            .iter()
            .filter(|(row, _)| *row == slot)
            .cloned()
            .collect(),
        adjacency_kinds: kinds(&facts.adjacency_kinds),
        reverse_adjacency_kinds: kinds(&facts.reverse_adjacency_kinds),
        kind_projection: fragments(&facts.kind_projection),
        history_kind_projection: fragments(&facts.history_kind_projection),
    }
}

/// Restores every per-slot fact of `summary` from its pages; the summary must
/// carry none of its own.
pub fn merge_facts(
    summary: &mut RegionHeadImage,
    pages: &mut [RegionHeadPage],
) -> Result<(), Cause> {
    let (entities, relations) = summary.history_frontiers.take_arenas();
    if !(entities.is_empty()
        && relations.is_empty()
        && summary.adjacency_kinds.is_empty()
        && summary.reverse_adjacency_kinds.is_empty()
        && summary.kind_projection.is_empty()
        && summary.history_kind_projection.is_empty())
    {
        return Err(Cause::Damaged);
    }
    let (mut entities, mut relations) = (entities, relations);
    let mut current = BTreeMap::new();
    let mut history = BTreeMap::new();
    for page in pages.iter_mut() {
        let facts = std::mem::take(&mut page.facts);
        match page.domain {
            SlotDomain::Entity => entities.extend(facts.frontiers),
            SlotDomain::Relation => relations.extend(facts.frontiers),
        }
        summary.adjacency_kinds.extend(facts.adjacency_kinds);
        summary
            .reverse_adjacency_kinds
            .extend(facts.reverse_adjacency_kinds);
        for (target, fragments) in [
            (&mut current, facts.kind_projection),
            (&mut history, facts.history_kind_projection),
        ] {
            for fragment in fragments {
                absorb(target, fragment)?;
            }
        }
    }
    summary.history_frontiers =
        crate::storage::overlay::PartitionHistoryFrontiers::from_arenas(entities, relations);
    summary.kind_projection = current.into_values().collect();
    summary.history_kind_projection = history.into_values().collect();
    Ok(())
}

/// A page's facts name only its own slots, ascending; adjacency kinds and
/// projection fragments belong to entity pages, and no fragment is empty.
pub(super) fn admit_facts(page: &RegionHeadPage) -> Result<(), Cause> {
    let inside = |slot: u64| page_start(slot) == page.first_slot;
    let ascending = |slots: &mut dyn Iterator<Item = u64>| {
        let slots: Vec<_> = slots.collect();
        slots.windows(2).all(|pair| pair[0] < pair[1]) && slots.iter().all(|slot| inside(*slot))
    };
    let facts = &page.facts;
    let entity_page = page.domain == SlotDomain::Entity;
    let fragments_fit = facts
        .kind_projection
        .iter()
        .chain(&facts.history_kind_projection)
        .all(|fragment| {
            !(fragment.outgoing.is_empty() && fragment.incoming.is_empty())
                && fragment
                    .outgoing
                    .iter()
                    .chain(&fragment.incoming)
                    .all(|slot| inside(*slot as u64))
        });
    let entity_facts_allowed = entity_page
        || (facts.adjacency_kinds.is_empty()
            && facts.reverse_adjacency_kinds.is_empty()
            && facts.kind_projection.is_empty()
            && facts.history_kind_projection.is_empty());
    if ascending(&mut facts.frontiers.iter().map(|(slot, _)| *slot))
        && ascending(&mut facts.adjacency_kinds.iter().map(|entry| entry.slot))
        && ascending(&mut facts.reverse_adjacency_kinds.iter().map(|entry| entry.slot))
        && fragments_fit
        && entity_facts_allowed
        && page.first_slot.checked_add(HEAD_PAGE_SLOTS).is_some()
    {
        Ok(())
    } else {
        Err(Cause::Damaged)
    }
}

fn absorb(
    merged: &mut BTreeMap<crate::identity::data::RelationId, RegionRelationProjection>,
    fragment: RegionRelationProjection,
) -> Result<(), Cause> {
    match merged.entry(fragment.relation) {
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(fragment);
        }
        std::collections::btree_map::Entry::Occupied(mut occupied) => {
            let entry = occupied.get_mut();
            if entry.kind != fragment.kind {
                return Err(Cause::Damaged);
            }
            entry.outgoing.extend(fragment.outgoing);
            entry.incoming.extend(fragment.incoming);
        }
    }
    Ok(())
}

fn facts_of(
    pages: &mut [RegionHeadPage],
    domain: SlotDomain,
    slot: u64,
) -> Result<&mut HeadPageSlotFacts, Cause> {
    let key = (domain, page_start(slot));
    let index = pages
        .binary_search_by(|page| (page.domain, page.first_slot).cmp(&key))
        .map_err(|_| Cause::Damaged)?;
    Ok(&mut pages[index].facts)
}
