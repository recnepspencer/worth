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
    let mut links = RecordLinks::default();
    let mut parents = BTreeSet::new();
    for transition in transitions {
        parents.extend(transition.parents.iter().map(|binding| binding.name));
        links.link(transition.records().collect());
    }
    for records in competing.values() {
        links.link(records.iter().copied().collect());
    }
    let mut components = Vec::new();
    let mut roots: Vec<_> = competing.into_iter().collect();
    roots.sort_by_key(|(key, _)| (!parents.contains(key), *key));
    for (key, records) in roots {
        let component = links.take_connected(records);
        if !component.is_empty() {
            components.push((key, component));
        }
    }
    components
}

/// Walk each retained transition at most once, even when it has many carriers.
#[derive(Default)]
pub(super) struct RecordLinks {
    links: BTreeMap<Record, Vec<usize>>,
    edges: Vec<Vec<Record>>,
    visited: BTreeSet<Record>,
}

impl RecordLinks {
    pub(super) fn link(&mut self, records: Vec<Record>) {
        for record in &records {
            self.links
                .entry(*record)
                .or_default()
                .push(self.edges.len());
        }
        self.edges.push(records);
    }

    pub(super) fn take_connected(&mut self, records: BTreeSet<Record>) -> BTreeSet<Record> {
        let mut remaining: Vec<_> = records.into_iter().collect();
        let mut component = BTreeSet::new();
        while let Some(record) = remaining.pop() {
            if self.visited.insert(record) {
                component.insert(record);
                for edge in self.links.remove(&record).into_iter().flatten() {
                    remaining.extend(std::mem::take(&mut self.edges[edge]));
                }
            }
        }
        component
    }
}
