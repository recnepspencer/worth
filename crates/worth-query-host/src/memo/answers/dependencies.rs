//! Compare only the observations selected by the branch frontier.
//! No store or graph lock survives into disclosure.
mod columns;
use super::predicates::Probe;
use super::{Error, MemoDisclosure, Pinned};
use crate::home::Fenced;
use crate::read::{
    coverage::{coverage_for, watched},
    pairs::PairsOf,
};
use columns::Columns;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::Arc,
};
use worth_id::CommitId;
use worth_query_runtime::Unknown;
use worth_query_settle::{Lowered, Settling};
use worth_relational::{
    EdgeDirection, PageRoutes, ReadView, ReadsToCompare, RecordedRead as Read, RecordedReads,
    WatchFootprint,
};
use worth_value::{decode_admitted, DecodeBudget};

/// How what an answer read at `from` reads here, for inspection, which
/// installs nothing.
pub(super) fn unmoved(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: CommitId,
    reads: &RecordedReads,
) -> Result<Compared, Error> {
    let Some(old) = previous(pinned, disclosure, from)? else {
        return Ok(Compared::Moved);
    };
    if !reads.can_compare(&old.view, &disclosure.view) {
        return Ok(Compared::Moved);
    }
    if from == disclosure.commit() {
        let none = ReadsToCompare::Crossed(BTreeSet::new());
        return compare(pinned, disclosure, reads, &old.view, &none);
    }
    compare(pinned, disclosure, reads, &old.view, &ReadsToCompare::All)
}

/// `from` as this disclosure's reader saw it, or `None` once another
/// posture would disclose it: a revocation at reopen could hide a
/// previously visible deletion. An unpublished head is compared with the
/// history it settles over, not with what the home published since.
pub(super) fn previous(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: CommitId,
) -> Result<Option<Fenced>, Error> {
    let opened = if pinned.is_attempt() {
        let settled = disclosure.view.settled_over(from).map_err(Error::from);
        Unknown::Commit
            .absent(settled)?
            .map(|view| {
                let posture = view.posture()?.into();
                Ok::<_, Error>(Fenced { posture, view })
            })
            .transpose()?
    } else {
        pinned
            .core
            .try_open_view(pinned.branch(), pinned.reader, Some(from))?
    };
    Ok(opened.filter(|old| old.posture == disclosure.posture))
}

impl Columns {
    fn unchanged(&self, old: &ReadView, new: &ReadView, page: NonZeroUsize) -> Result<bool, Error> {
        if !self.tables.is_empty() {
            return Ok(new.same_projection(old, &self.rows, &self.tables, page)?);
        }
        let keys: Vec<_> = self
            .rows
            .iter()
            .flat_map(|(&row, fields)| fields.iter().map(move |&aspect| (row, aspect)))
            .collect();
        Ok(keys.is_empty() || new.same_observations(old, &keys)?)
    }
}

fn route(relation: u32, incoming: bool) -> (u32, EdgeDirection) {
    (
        relation,
        if incoming {
            EdgeDirection::In
        } else {
            EdgeDirection::Out
        },
    )
}
/// The projection retained if too many distinct pages widen to one producer.
pub(super) fn page_routes(
    lowered: &Lowered,
    by: &Settling,
) -> Result<worth_relational::PageRoutes, Error> {
    let mut watch = watched(lowered, by.table(), WatchFootprint::new());
    if !by.ends().is_empty() {
        for slot in lowered.layout(by.table())?.field_slots() {
            watch = watch.with(by.table(), slot.aspect());
        }
    }
    for end in by.ends() {
        if let Some((_, field, _, _)) = lowered.index(end.index())?.spatial() {
            watch = watch.with(end.table(), lowered.layout(end.table())?.aspect_of(field)?);
        }
    }
    Ok(worth_relational::PageRoutes::recording(&watch))
}
/// What the direct reads of an answer say about it. An answer that asked
/// others is never settled by its own reads alone.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Compared {
    Moved,
    /// Everything it read reads the same, and it asked nothing.
    Same,
    /// Everything it read reads the same. Each answer it was given still has
    /// to be settled and compared, in the order it asked.
    Asks,
}

pub(super) fn compare(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    recorded: &RecordedReads,
    old: &ReadView,
    selection: &ReadsToCompare,
) -> Result<Compared, Error> {
    // A branch frontier selects direct comparisons only. Even when it
    // selected no edges, an answer with children still owes validation.
    // A merge borrows the target commit id, but cannot certify an
    // answer selected from that commit's first-parent history.
    if disclosure.view.is_candidate()
        && recorded
            .reads()
            .iter()
            .any(|r| matches!(r, Read::Witness { selected: true, .. }))
    {
        return Ok(Compared::Moved);
    }
    if !same_direct(pinned, disclosure, recorded, old, selection)? {
        return Ok(Compared::Moved);
    }
    Ok(if recorded.asked() {
        Compared::Asks
    } else {
        Compared::Same
    })
}

fn same_direct(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    recorded: &RecordedReads,
    old: &ReadView,
    selection: &ReadsToCompare,
) -> Result<bool, Error> {
    let validation = disclosure.view.for_candidates().map(|view| MemoDisclosure {
        posture: disclosure.posture,
        view: Arc::new(view),
    });
    let disclosure = validation.as_ref().unwrap_or(disclosure);
    let reads = recorded.reads();
    let page = pinned.core.engine_config().memo_policy().diff_page_size();
    let mut columns = Columns::default();
    let lowered = &pinned.core.lowered;
    let mut predicates = BTreeMap::<Probe<'_>, Vec<&[u8]>>::new();
    let new = &disclosure.view;
    let mut relations = BTreeSet::new();
    let mut neighbours = Vec::new();
    let mut selected: Vec<_> = match selection {
        ReadsToCompare::All => reads.iter().collect(),
        ReadsToCompare::Crossed(indices) => indices.iter().filter_map(|&i| reads.get(i)).collect(),
    };
    selected.retain(|read| !matches!(read, Read::Asked { .. }));
    pinned.core.readings.lock()?.compared += worth_id::usize_to_u64(selected.len());
    let mut selected = selected.into_iter().peekable();
    while let Some(read) = selected.next() {
        match read {
            // The direct selection above excludes child edges. Fail closed
            // if a future selector hands one to the direct comparator.
            Read::Asked { .. } => return Ok(false),
            Read::Resolution(name, selection) => {
                if !old.same_resolution(new, *name, selection)? {
                    return Ok(false);
                }
            }
            Read::Lineage(name, scheme) => {
                if old.lineage_links(*name, *scheme)? != new.lineage_links(*name, *scheme)? {
                    return Ok(false);
                }
            }
            Read::HeldName(id) => {
                if old.name_of(*id)? != new.name_of(*id)? {
                    return Ok(false);
                }
            }
            Read::Witness {
                subject,
                table,
                selected,
            } => {
                if !new.same_answers(old, *subject, *table)?
                    || (*selected
                        && old.commit() != new.commit()
                        && !super::answer::same_standing(pinned, old, new, *subject, *table)?)
                {
                    return Ok(false);
                }
            }
            Read::Group {
                aspect, owner, key, ..
            } => {
                if !new.same_group(old, *aspect, *owner, key)? {
                    return Ok(false);
                }
            }
            Read::Row { row, aspects } => {
                let keys = columns.rows.entry(*row).or_default();
                if !columns::include(lowered, row.table(), aspects, keys) {
                    return Ok(false);
                }
            }
            Read::Table { table, aspects, .. }
            | Read::Index {
                table,
                projected: aspects,
                ..
            } => {
                let keys = columns.tables.entry(*table).or_default();
                if !columns::include(lowered, *table, aspects, keys) {
                    return Ok(false);
                }
                if let Read::Table { outputs, .. } = read {
                    keys.extend(outputs);
                }
            }
            Read::Output { row, aspect, .. } => columns
                .rows
                .entry(*row)
                .or_default()
                .extend([worth_relational::PRESENCE, *aspect]),
            Read::Neighbours {
                relation,
                owner,
                incoming,
                limit,
            } => {
                neighbours.push((route(*relation, *incoming), *owner, *limit));
                if !matches!(selected.peek(), Some(Read::Neighbours { .. })) {
                    if !new.same_neighbours(old, &neighbours)? {
                        return Ok(false);
                    }
                    neighbours.clear();
                }
            }
            Read::NeighbourBatch {
                relation,
                sources,
                incoming,
                limit,
                ..
            } => {
                let route = route(*relation, *incoming);
                let (pairs, truncated) = old.adjacent_many_then(route, sources, *limit)?;
                if (pairs, truncated) != new.adjacent_many(route, sources, *limit)? {
                    return Ok(false);
                }
            }
            Read::Relation { relation } => {
                relations.insert(*relation);
            }
            Read::Query {
                selector,
                operands,
                projected,
                ..
            } => predicates
                .entry(Probe::Query(selector, projected))
                .or_default()
                .push(operands),
            Read::Area {
                index,
                operands,
                projected,
                ..
            } => predicates
                .entry(Probe::Spatial(index, projected))
                .or_default()
                .push(operands),
            Read::Coverage {
                producer,
                partition,
                routes,
            } => {
                let by = lowered.settled_by(producer)?;
                let same = if let Some((side, key)) = partition {
                    let asked = (by.table(), *side, *key);
                    let gaps = |view: &ReadView, routes: &mut PageRoutes| {
                        coverage_for(view, lowered, std::iter::once(asked), routes, |_| {})
                    };
                    let was = gaps(old, &mut Default::default())?;
                    routes.still_covers(new, |view, now| gaps(view, now).map(|g| g == was))?
                } else {
                    routes.unchanged(old, new, page)?
                };
                if !same {
                    return Ok(false);
                }
            }
            Read::Pairs {
                producer,
                operands,
                routes,
            } => {
                let by = lowered.settled_by(producer)?;
                let asked: PairsOf = decode_admitted(operands, DecodeBudget::STORED)?;
                let was = asked.answer(old, lowered, by, &mut Default::default())?;
                if !routes.still_covers(new, |view, now| {
                    asked.answer(view, lowered, by, now).map(|page| page == was)
                })? {
                    return Ok(false);
                }
            }
        }
    }
    if !relations.is_empty() {
        let mut changed = false;
        new.changed_adjacency_from(old, relations, false, &mut |_, _, _| changed = true)?;
        if changed {
            return Ok(false);
        }
    }
    Ok(columns.unchanged(old, new, page)?
        && super::predicates::valid(pinned, disclosure, old, predicates)?)
}
