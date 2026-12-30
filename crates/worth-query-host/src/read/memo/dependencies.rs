//! Compare only the observations selected by the branch frontier.
//! No store or graph lock survives into disclosure.
mod columns;
use super::predicates::Probe;
use super::{keys, record, Cached, Error, MemoDisclosure, Pinned};
use crate::memo::stored::Demand;
use crate::read::{
    coverage::{coverage, watched},
    pairs::PairsOf,
};
use crate::schema::{IndexPlan, Lowered, Settling};
use columns::Columns;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::Arc,
};
use worth_id::CommitId;
use worth_relational::{
    EdgeDirection, ReadView, ReadingKey, ReadsToCompare, RecordedRead as Read, RecordedReads,
    Standing, WatchFootprint,
};
use worth_value::{decode_admitted, DecodeBudget};

// A missing view means the caller must recompute privately, even on a match.
type Resident = (Arc<Cached>, Option<Arc<ReadView>>);

pub(super) fn resident(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    key: ReadingKey,
) -> Result<Option<Resident>, Error> {
    let graph = pinned.core.rel.readings();
    let at = disclosure.commit();
    let mut tried = Vec::new();
    loop {
        let Some((cached, standing)) = pinned.core.memo.lock()?.lookup(key, at, &tried)? else {
            return Ok(None);
        };
        if !record::installed(pinned, &cached.reads) {
            match standing {
                Standing::Current(id) | Standing::Compare { id, .. } => tried.push(id),
                Standing::Unknown => return Ok(None),
            }
            continue;
        }
        match standing {
            Standing::Current(_) => {
                let view = disclosure.relying(pinned, &cached)?;
                return Ok(Some((cached, view)));
            }
            Standing::Unknown => return Ok(None),
            Standing::Compare {
                id,
                basis,
                reads,
                token,
            } => {
                let Some(old) = keys::previous(pinned, disclosure, basis)? else {
                    tried.push(id);
                    continue;
                };
                if !compare(pinned, disclosure, &cached.reads, &old.view, &reads)? {
                    graph.lock()?.refute(id, at, token);
                    tried.push(id);
                    continue;
                }
                // A hidden witness can make a deleted row look unchanged.
                // Only an authorized head answer can extend the span.
                let view = disclosure.relying(pinned, &cached)?;
                if view.is_none()
                    || disclosure.fenced_by_another()
                    || graph.lock()?.confirm(id, at, token)
                {
                    return Ok(Some((cached, view)));
                }
            }
        }
    }
}

/// An answer a branch this one forked from holds, now kept as `demand`. Those
/// it demanded are named for that branch's slots, never for this one's.
pub(super) fn fork(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    (key, demand): (ReadingKey, Demand),
) -> Option<Cached> {
    let graph = pinned.core.rel.readings();
    let candidates = graph.lock().ok()?.ancestors(&key, &disclosure.view);
    for candidate in candidates {
        let Some(cached) = pinned.core.memo.lock().ok()?.candidate(candidate.id) else {
            continue;
        };
        let Ok(Some(old)) =
            pinned
                .core
                .try_open_view(candidate.id.branch(), pinned.reader, Some(candidate.at))
        else {
            continue;
        };
        if old.posture.bytes() != candidate.posture || !record::installed(pinned, &cached.reads) {
            continue;
        }
        // The caller checks every witness against the fork before admission.
        if compare(
            pinned,
            disclosure,
            &cached.reads,
            &old.view,
            &ReadsToCompare::All,
        )
        .unwrap_or(false)
        {
            return Some(Cached {
                demand,
                demands: crate::memo::Demands::unnamed_if(cached.demands.any()),
                ..cached.at(disclosure.commit())
            });
        }
    }
    None
}

pub(super) fn durable(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    cached: &Cached,
) -> Result<bool, Error> {
    let Some(old) = keys::previous(pinned, disclosure, cached.from)? else {
        return Ok(false);
    };
    if !cached.reads.can_compare(&old.view, &disclosure.view) {
        return Ok(false);
    }
    compare(
        pinned,
        disclosure,
        &cached.reads,
        &old.view,
        &ReadsToCompare::All,
    )
}

/// Whether everything a durable row names reads here as it did at `from`,
/// for inspection, which needs no output and installs nothing.
pub(super) fn unmoved(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: CommitId,
    reads: &RecordedReads,
) -> Result<bool, Error> {
    if from == disclosure.commit() {
        return Ok(true);
    }
    let Some(old) = keys::previous(pinned, disclosure, from)? else {
        return Ok(false);
    };
    if !reads.can_compare(&old.view, &disclosure.view) {
        return Ok(false);
    }
    compare(pinned, disclosure, reads, &old.view, &ReadsToCompare::All)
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
    let mut watch = watched(lowered, by.table, WatchFootprint::new());
    if !by.ends.is_empty() {
        for slot in &lowered.layout(by.table)?.slots {
            watch = watch.with(by.table, slot.aspect);
        }
    }
    for end in &by.ends {
        if let IndexPlan::Spatial { field, .. } = lowered.index(end.index)?.plan {
            watch = watch.with(end.table, lowered.layout(end.table)?.aspect_of(field)?);
        }
    }
    Ok(worth_relational::PageRoutes::recording(&watch))
}
pub(super) fn compare(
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
    let page = pinned.core.config.engine.memo_policy().diff_page_size();
    let mut columns = Columns::default();
    let lowered = &pinned.core.lowered;
    let mut predicates = BTreeMap::<Probe<'_>, Vec<&[u8]>>::new();
    let new = &disclosure.view;
    let mut relations = BTreeSet::new();
    let mut selected: Vec<_> = match selection {
        ReadsToCompare::All => reads.iter().collect(),
        ReadsToCompare::Crossed(indices) => indices.iter().filter_map(|&i| reads.get(i)).collect(),
    };
    selected.retain(|read| !matches!(read, Read::Asked { .. }));
    pinned.core.readings.lock()?.compared += worth_id::usize_to_u64(selected.len());
    for read in selected {
        match read {
            Read::Asked { .. } => continue,
            Read::Resolution(name, selection) => {
                if !old.same_resolution(new, *name, selection)? {
                    return Ok(false);
                }
            }
            Read::HeldName(id) => {
                if old.name_of(*id)? != new.name_of(*id)? {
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
                let route = route(*relation, *incoming);
                if old.adjacent(route, *owner, *limit)?.steps()
                    != new.adjacent(route, *owner, *limit)?.steps()
                {
                    return Ok(false);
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
                    let asked = (by.table, std::slice::from_ref(side), *key);
                    let was = coverage(old, lowered, asked, &mut Default::default())?;
                    routes.still_covers(new, |view, now| {
                        coverage(view, lowered, asked, now).map(|g| g == was)
                    })?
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

pub(super) fn preview(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    identity: [u8; 32],
) -> Result<Option<Arc<Cached>>, Error> {
    let key = disclosure.key(identity);
    let mut tried = Vec::new();
    loop {
        let Some(private) = pinned.core.rel.readings().lock()?.preview(&key, &tried) else {
            return Ok(None);
        };
        let (id, basis) = private.candidate();
        tried.push(id);
        let Some(cached) = pinned.core.memo.lock()?.peek(id) else {
            continue;
        };
        let Some(old) = keys::previous(pinned, disclosure, basis)? else {
            continue;
        };
        let (reads, built) = private.advance(&old.view, &disclosure.view)?;
        if built {
            pinned.core.readings.lock()?.preview_diffs += 1;
        }
        if record::installed(pinned, &cached.reads)
            && compare(pinned, disclosure, &cached.reads, &old.view, &reads)?
        {
            return Ok(Some(cached));
        }
    }
}
