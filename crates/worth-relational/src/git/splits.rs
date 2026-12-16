//! A typed split is one decision. Discover competing lineages before
//! reconciling holders, so a shared label or a reused holder cannot
//! introduce an independent choice between the two sets of children.

use std::collections::{BTreeMap, BTreeSet};

use crate::naming::{holder_key, is_lineage_row, lineage_key, NameHolder, NameState, Record};
use crate::rows::{Edge, RowKey, RowSpace, StoredCell};
use crate::schema::Schema;
use crate::Error;

use super::merge::{ConflictKind, MergeConflict, MergeOutcome, MergeSides, Resolutions, Side};

pub(super) fn typed(schema: &Schema, cell: &StoredCell) -> Result<bool, Error> {
    Ok(schema
        .scheme(Record::decode(cell)?.scheme)?
        .entity_table()
        .is_some())
}

fn record(rows: &RowSpace, key: &RowKey) -> Result<Option<Record>, Error> {
    rows.get(key)?
        .map(|row| Record::decode(row.cell()))
        .transpose()
}

fn mark_holder(decided: &mut BTreeSet<RowKey>, state: NameState) {
    if let NameState::Live {
        holder: NameHolder::Relation(edge),
    } = state
    {
        decided.extend(Edge::from(edge).keys());
        decided.extend(holder_key(NameHolder::Relation(edge)));
    }
}

/// Relation batches use finite labels. Their parent is resolved per row,
/// before typed splits are settled. Follow the chosen split for admission
/// only, leaving each child's own merge result intact.
pub(super) fn mark_relation_split(
    target: &RowSpace,
    keys: &BTreeSet<RowKey>,
    root: &RowKey,
    decided: &mut BTreeSet<RowKey>,
) -> Result<(), Error> {
    let Some(parent) = record(target, root)? else {
        return Ok(());
    };
    if !matches!(parent.state.holder(), NameHolder::Relation(_)) || parent.successors.is_empty() {
        return Ok(());
    }
    decided.insert(*root);
    mark_holder(decided, parent.state);
    let mut pending = parent.successors;
    while let Some(name) = pending.pop() {
        let key = lineage_key(name);
        if keys.contains(&key)
            && decided.insert(key)
            && let Some(child) = record(target, &key)?
        {
            mark_holder(decided, child.state);
            pending.extend(child.successors);
        }
    }
    Ok(())
}

pub(super) fn settle_splits(
    schema: &Schema,
    sides: &MergeSides<'_>,
    keys: &BTreeSet<RowKey>,
    resolutions: &Resolutions,
    outcome: &mut MergeOutcome,
) -> Result<(), Error> {
    let mut disputes = BTreeMap::new();
    let mut climbed = BTreeSet::new();
    for conflict in &outcome.conflicts {
        if !is_lineage_row(&conflict.key) {
            continue;
        }
        let mut root = *conflict;
        loop {
            let target = record(sides.target, &root.key)?;
            let source = record(sides.source, &root.key)?;
            let Some(row) = target.as_ref().or(source.as_ref()) else {
                break;
            };
            if schema.scheme(row.scheme)?.entity_table().is_none() {
                break;
            }
            // A rejected child can change again on the other branch.
            // Its incoming edge must be chosen with it. Climb missing
            // parents to the first shared record, once per missing path.
            // A collision on a shared child disputes its birth split too.
            if (target.is_none()
                || source.is_none()
                || root.kind == ConflictKind::OccurrenceCollision)
                && let [parent] = row.parents.as_slice()
            {
                if !climbed.insert(root.key) {
                    break;
                }
                root = MergeConflict::new(lineage_key(*parent), ConflictKind::Naming);
                continue;
            }
            disputes.insert(root.key, root);
            break;
        }
    }
    if !disputes.is_empty() {
        choose_lineages(sides, keys, resolutions, outcome, disputes)?;
    }
    if outcome.conflicts.is_empty() {
        check_links(schema, sides.target, outcome)?;
    }
    Ok(())
}

fn choose_lineages(
    sides: &MergeSides<'_>,
    keys: &BTreeSet<RowKey>,
    resolutions: &Resolutions,
    outcome: &mut MergeOutcome,
    disputes: BTreeMap<RowKey, MergeConflict>,
) -> Result<(), Error> {
    // A typed child has one parent. Walk both versions, including the
    // losing descendants that must disappear. Only the outermost dispute
    // in a subtree needs a decision.
    let mut children = BTreeMap::new();
    let mut nested = BTreeSet::<RowKey>::new();
    let mut pending: Vec<_> = disputes.keys().copied().collect();
    while let Some(key) = pending.pop() {
        if children.contains_key(&key) {
            continue;
        }
        let mut next = BTreeSet::new();
        for side in [sides.target, sides.source] {
            if let Some(row) = record(side, &key)? {
                next.extend(row.successors.into_iter().map(lineage_key));
            }
        }
        nested.extend(&next);
        pending.extend(&next);
        children.insert(key, next);
    }
    outcome.conflicts.retain(|c| !children.contains_key(&c.key));
    outcome
        .writes
        .retain(|(key, _)| !children.contains_key(key));
    for (root, conflict) in disputes {
        if nested.contains(&root) {
            continue;
        }
        let selected = match resolutions.choice(&root) {
            Some(Side::Target) => sides.target,
            Some(Side::Source) => sides.source,
            None => {
                // The unresolved draft cannot land. Keep the target's
                // claims together while the gate judges the conflict.
                outcome.conflicts.push(conflict);
                sides.target
            }
        };
        pending.push(root);
        while let Some(key) = pending.pop() {
            if let Some(next) = children.remove(&key) {
                pending.extend(next);
            }
            if keys.contains(&key) {
                let after = selected.get(&key)?.map(|row| row.cell().clone());
                if after.is_some() || sides.target.get(&key)?.is_some() {
                    outcome.decided.insert(key);
                    if let Some(cell) = &after {
                        mark_holder(&mut outcome.decided, Record::decode(cell)?.state);
                    }
                    outcome.writes.push((key, after));
                }
            }
        }
    }
    outcome.writes.sort_unstable_by_key(|(key, _)| *key);
    outcome
        .conflicts
        .sort_unstable_by_key(|conflict| conflict.key);
    Ok(())
}

/// Each added or removed parent link must also change its child's back
/// link. Compare only changed edges, including removals. This also covers
/// replay onto a history that lacks part of the original split.
fn check_links(
    schema: &Schema,
    target: &RowSpace,
    outcome: &mut MergeOutcome,
) -> Result<(), Error> {
    let mut unmatched = BTreeSet::new();
    for (key, after) in &outcome.writes {
        if !is_lineage_row(key) {
            continue;
        }
        let before = target.get(key)?;
        for cell in [before.as_ref().map(|row| row.cell()), after.as_ref()]
            .into_iter()
            .flatten()
        {
            let record = Record::decode(cell)?;
            if schema.scheme(record.scheme)?.entity_table().is_none() {
                continue;
            }
            let incoming = record.parents.iter().map(|p| (*p, record.name));
            let outgoing = record.successors.iter().map(|c| (record.name, *c));
            for link in incoming.chain(outgoing) {
                if !unmatched.remove(&link) {
                    unmatched.insert(link);
                }
            }
        }
    }
    if let Some((parent, _)) = unmatched.first() {
        outcome.conflicts.push(MergeConflict::new(
            lineage_key(*parent),
            ConflictKind::Naming,
        ));
    }
    Ok(())
}
