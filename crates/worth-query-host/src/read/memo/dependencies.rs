//! Compare only the observations selected by the branch frontier.
//! No store or graph lock survives into disclosure.
mod columns;
use super::predicates::Probe;
use super::{keys, record, Cached, Error, MemoDisclosure, Pinned, DIFF_PAGE};
use crate::read::coverage::{corrupt, coverage, watched};
use crate::schema::{IndexPlan, Lowered, Settling};
use columns::Columns;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::ControlFlow,
    sync::Arc,
};
use worth_id::{CommitId, EntityId};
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

pub(super) fn fork(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    key: ReadingKey,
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
                identity: Default::default(),
                outside: Default::default(),
                from: disclosure.commit(),
                publication: None,
                reads: cached.reads.clone(),
                value: cached.value.clone(),
                witnesses: cached.witnesses.clone(),
                inputs: cached.inputs.clone(),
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
    fn unchanged(&self, old: &ReadView, new: &ReadView) -> Result<bool, Error> {
        if self.tables.is_empty() {
            if self.rows.is_empty() {
                return Ok(true);
            }
            let keys: Vec<_> = self
                .rows
                .iter()
                .flat_map(|(&row, fields)| fields.iter().map(move |&aspect| (row, aspect)))
                .collect();
            return Ok(new.same_observations(old, &keys)?);
        }
        let mut same = true;
        new.changed_aspect_pages(old, Some(&self.watch()), DIFF_PAGE, |page| {
            for row in page {
                if self
                    .rows
                    .get(&row.entity)
                    .into_iter()
                    .chain(self.tables.get(&row.entity.table()))
                    .any(|fields| fields.contains(&row.aspect))
                {
                    same = false;
                    return Ok::<_, Error>(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        })?;
        Ok(same)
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
/// Whether no page of rows settled `by` one producer can have moved: neither
/// its coverage, nor for pairs the rows and the boxes of their ends.
fn pages_unchanged(
    lowered: &Lowered,
    by: &Settling,
    old: &ReadView,
    new: &ReadView,
) -> Result<bool, Error> {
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
    let mut same = true;
    new.changed_row_pages(old, &watch, DIFF_PAGE, |_| {
        same = false;
        Ok::<_, Error>(ControlFlow::Break(()))
    })?;
    Ok(same)
}
fn compare(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    recorded: &RecordedReads,
    old: &ReadView,
    selection: &ReadsToCompare,
) -> Result<bool, Error> {
    let reads = recorded.reads();
    let mut columns = Columns::default();
    let lowered = &pinned.core.lowered;
    let mut predicates = BTreeMap::<Probe, Vec<&[u8]>>::new();
    let new = &disclosure.view;
    let mut relations = BTreeSet::new();
    let selected: Vec<_> = match selection {
        ReadsToCompare::All => reads.iter().collect(),
        ReadsToCompare::Crossed(indices) => indices.iter().filter_map(|&i| reads.get(i)).collect(),
    };
    pinned.core.readings.lock()?.compared += worth_id::usize_to_u64(selected.len());
    for read in selected {
        match read {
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
            Read::Table { table, aspects }
            | Read::Index {
                table,
                projected: aspects,
                ..
            } => {
                let keys = columns.tables.entry(*table).or_default();
                if !columns::include(lowered, *table, aspects, keys) {
                    return Ok(false);
                }
                // Coarsening can merge explicit outputs into a whole-table read.
                if aspects.is_empty() && recorded.coarsening() != 0 {
                    keys.extend(lowered.table_outputs(*table));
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
                selector, operands, ..
            } => predicates
                .entry(Probe::Query(selector))
                .or_default()
                .push(operands),
            Read::Area {
                index, operands, ..
            } => predicates
                .entry(Probe::Spatial(index))
                .or_default()
                .push(operands),
            Read::Coverage {
                producer,
                partition,
            } => {
                let by = lowered.settled_by(producer)?;
                let same = match partition {
                    Some(bytes) => {
                        let (side, key): (u64, EntityId) =
                            decode_admitted(bytes, DecodeBudget::STORED)?;
                        let sides = [usize::try_from(side).map_err(|_| corrupt())?];
                        let asked = (by.table, sides.as_slice(), key);
                        coverage(old, lowered, asked)? == coverage(new, lowered, asked)?
                    }
                    None => pages_unchanged(lowered, by, old, new)?,
                };
                if !same {
                    return Ok(false);
                }
            }
            Read::Pairs { producer, operands } => predicates
                .entry(Probe::Pairs(producer))
                .or_default()
                .push(operands),
        }
    }
    if !relations.is_empty() {
        let mut changed = false;
        new.changed_adjacency_from(old, relations, false, &mut |_, _, _| changed = true)?;
        if changed {
            return Ok(false);
        }
    }
    Ok(columns.unchanged(old, new)?
        && super::predicates::valid(pinned, disclosure, old, predicates)?)
}

pub(super) fn preview(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    identity: [u8; 32],
) -> Result<Option<Arc<Cached>>, Error> {
    if !disclosure.view.epoch_certified() {
        return Ok(None);
    }
    let key = ReadingKey::new(identity, disclosure.posture.bytes(), &disclosure.view);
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
        let reads = private.advance(&old.view, &disclosure.view)?;
        if record::installed(pinned, &cached.reads)
            && compare(pinned, disclosure, &cached.reads, &old.view, &reads)?
        {
            return Ok(Some(cached));
        }
    }
}
