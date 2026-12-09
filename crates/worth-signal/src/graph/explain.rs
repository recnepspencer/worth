//! Explaining a node from what the graph already records: the reads of its
//! last evaluation and the `(RecoveryEpoch, CommitSeq)` stamps at which
//! each thing it read last changed.

use std::collections::BTreeSet;

use worth_id::Stamp;
use worth_ptree::Stamped;

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::slot::Kind;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::Error;

// v2-guard: plain-data
/// One read of a node's last evaluation, beside what its target holds now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reading<K> {
    Node {
        node: NodeId,
        tolerant: bool,
        seen: Stamp,
        now: Stamp,
    },
    Row {
        source: SourceId,
        key: K,
        aspects: AspectMask,
        read_at: Stamp,
        written_since: AspectMask,
    },
    Range {
        source: SourceId,
        low: K,
        high: K,
        rows_seen: u64,
        rows_now: u64,
        newest_now: Option<Stamp>,
    },
}

// v2-guard: plain-data
/// A node's state and the reads it rests on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Explanation<K> {
    pub node: NodeId,
    pub input: bool,
    pub current: bool,
    /// When the output last changed exactly, and beyond tolerance.
    pub changed_at: Stamp,
    pub tolerant_changed_at: Stamp,
    /// A closed `When` gate is holding a change back.
    pub held: bool,
    pub readings: Vec<Reading<K>>,
}

// v2-guard: plain-data
/// One link of a chain of changes, newest first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cause<K> {
    /// A derived node whose output changed at `at`.
    Node {
        node: NodeId,
        at: Stamp,
    },
    /// An input set at `at`.
    Input {
        node: NodeId,
        at: Stamp,
    },
    Row {
        source: SourceId,
        key: K,
        at: Stamp,
    },
    Range {
        source: SourceId,
        low: K,
        high: K,
        at: Stamp,
    },
}

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Graph<K, V> {
    pub fn explain(&self, node: NodeId) -> Result<Explanation<K>, Error> {
        let slot = self.slot(node)?;
        let readings = slot.deps.iter().map(|dep| self.reading(dep)).collect();
        Ok(Explanation {
            node,
            input: matches!(slot.kind, Kind::Input),
            current: !self.marks[node.index()],
            changed_at: slot.stamps.exact,
            tolerant_changed_at: slot.stamps.tolerant,
            held: slot.held,
            readings,
        })
    }

    /// Why `node` last changed: the chain from it, through the most recent
    /// change among the reads of each link, down to the write that started
    /// it.
    pub fn why_changed(&self, node: NodeId) -> Result<Vec<Cause<K>>, Error> {
        self.slot(node)?;
        let mut chain = Vec::new();
        let mut visited = BTreeSet::new();
        let mut next = Some(node.index());
        while let Some(at) = next.filter(|at| visited.insert(*at)) {
            next = self.cause_of(at, &mut chain);
        }
        Ok(chain)
    }

    /// Appends the causes `node` itself accounts for; returns the node the
    /// chain continues through, if any.
    fn cause_of(&self, node: usize, chain: &mut Vec<Cause<K>>) -> Option<usize> {
        let slot = &self.nodes[node];
        let (id, at) = (NodeId::new(node), slot.stamps.exact);
        if matches!(slot.kind, Kind::Input) {
            chain.push(Cause::Input { node: id, at });
            return None;
        }
        chain.push(Cause::Node { node: id, at });
        let newest = slot.deps.iter().max_by_key(|dep| self.changed_at(dep))?;
        // An async node that changed after everything it read changed by a
        // result or the clock, not by a read.
        if self.obligations.get(node).is_some() && self.changed_at(newest) < at {
            return None;
        }
        let at = self.changed_at(newest);
        match newest {
            Dep::Node { node, .. } => return Some(*node),
            Dep::Row { source, key, .. } => {
                chain.push(Cause::Row {
                    source: SourceId::new(*source),
                    key: key.clone(),
                    at,
                });
            }
            Dep::Range {
                source, low, high, ..
            } => {
                let (low, high) = (low.clone(), high.clone());
                chain.push(Cause::Range {
                    source: SourceId::new(*source),
                    low,
                    high,
                    at,
                });
            }
        }
        None
    }

    /// When the target of `dep` last changed in a way `dep` would see.
    fn changed_at(&self, dep: &Dep<K>) -> Stamp {
        match dep {
            Dep::Node {
                node,
                tolerant: false,
                ..
            } => self.nodes[*node].stamps.exact,
            Dep::Node {
                node,
                tolerant: true,
                ..
            } => self.nodes[*node].stamps.tolerant,
            // A removed row keeps no stamp; its removal shows as the read.
            Dep::Row {
                source,
                key,
                read_at,
                ..
            } => {
                let Ok(row) = self.sources[*source].rows.get(key);
                row.map_or(*read_at, |row| row.stamp())
            }
            Dep::Range {
                source, low, high, ..
            } => {
                let Ok(rows) = self.sources[*source].rows.range_summary(low..=high);
                rows.max_stamp().unwrap_or(Stamp::ZERO)
            }
        }
    }

    fn reading(&self, dep: &Dep<K>) -> Reading<K> {
        match dep {
            Dep::Node {
                node,
                tolerant,
                seen,
            } => Reading::Node {
                node: NodeId::new(*node),
                tolerant: *tolerant,
                seen: *seen,
                now: self.changed_at(dep),
            },
            Dep::Row {
                source,
                key,
                aspects,
                read_at,
                ..
            } => Reading::Row {
                source: SourceId::new(*source),
                key: key.clone(),
                aspects: *aspects,
                read_at: *read_at,
                written_since: {
                    let Ok(row) = self.sources[*source].rows.get(key);
                    row.map_or(AspectMask::ALL, |row| row.written_since(*read_at))
                },
            },
            Dep::Range {
                source,
                low,
                high,
                seen,
            } => {
                let Ok(now) = self.sources[*source].rows.range_summary(low..=high);
                Reading::Range {
                    source: SourceId::new(*source),
                    low: low.clone(),
                    high: high.clone(),
                    rows_seen: seen.count(),
                    rows_now: now.count(),
                    newest_now: now.max_stamp(),
                }
            }
        }
    }
}
