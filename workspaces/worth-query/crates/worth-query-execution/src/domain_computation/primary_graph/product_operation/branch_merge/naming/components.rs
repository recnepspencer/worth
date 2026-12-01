//! A naming choice covers each connected set of competing transitions.

use std::collections::{BTreeMap, BTreeSet};

use worth_relational::facade::lineage::{LineageRecordTarget as Record, PersistentNameKey as Key};

use super::history::Transition;

/// Coalesce collisions connected by lineage. A conflicting predecessor is
/// the review subject for its successors, even if individual births collide.
pub(super) fn connected_conflicts<'a>(
    competing: BTreeMap<Key, BTreeSet<Record>>,
    transitions: impl Iterator<Item = &'a Transition>,
) -> Vec<(Key, BTreeSet<Record>)> {
    let mut links = BTreeMap::<Record, Vec<usize>>::new();
    let mut edges = Vec::<Vec<Record>>::new();
    let mut parents = BTreeSet::new();
    let mut link = |records: Vec<Record>| {
        for record in &records {
            links.entry(*record).or_default().push(edges.len());
        }
        edges.push(records);
    };
    for transition in transitions {
        parents.extend(transition.parents.iter().map(|binding| binding.name));
        link(transition.records().collect());
    }
    for records in competing.values() {
        link(records.iter().copied().collect());
    }
    let mut visited = BTreeSet::new();
    let mut components = Vec::new();
    let mut roots: Vec<_> = competing.into_iter().collect();
    roots.sort_by_key(|(key, _)| (!parents.contains(key), *key));
    for (key, records) in roots {
        let mut remaining: Vec<_> = records.into_iter().collect();
        let mut component = BTreeSet::new();
        while let Some(record) = remaining.pop() {
            if visited.insert(record) {
                component.insert(record);
                for edge in links.remove(&record).into_iter().flatten() {
                    remaining.extend(std::mem::take(&mut edges[edge]));
                }
            }
        }
        if !component.is_empty() {
            components.push((key, component));
        }
    }
    components
}
