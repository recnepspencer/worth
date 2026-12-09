//! Explaining a node from what the graph already records: the reads of its
//! last evaluation and the `(RecoveryEpoch, CommitSeq)` stamps at which
//! each thing it read last changed.

use std::collections::BTreeSet;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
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

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    pub fn explain(&self, node: NodeId) -> Result<Explanation<K>, Error<N::Error>> {
        self.check(node)?;
        let slot = self
            .branch
            .slots
            .get(node.index())
            .ok_or(Error::UnknownNode { node })?;
        let readings = slot
            .deps
            .iter()
            .map(|dep| self.reading(dep))
            .collect::<Result<_, _>>()?;
        Ok(Explanation {
            node,
            input: self.schema.is_input(node.index()),
            current: !self.branch.marks[node.index()],
            changed_at: slot.stamps.exact,
            tolerant_changed_at: slot.stamps.tolerant,
            held: slot.held,
            readings,
        })
    }

    /// Why `node` last changed: the chain from it, through the most recent
    /// change among the reads of each link, down to the write that started
    /// it.
    pub fn why_changed(&self, node: NodeId) -> Result<Vec<Cause<K>>, Error<N::Error>> {
        self.check(node)?;
        let mut chain = Vec::new();
        let mut visited = BTreeSet::new();
        let mut next = Some(node.index());
        while let Some(at) = next.filter(|at| visited.insert(*at)) {
            next = self.cause_of(at, &mut chain)?;
        }
        Ok(chain)
    }

    /// Appends the causes `node` itself accounts for; returns the node the
    /// chain continues through, if any.
    fn cause_of(
        &self,
        node: usize,
        chain: &mut Vec<Cause<K>>,
    ) -> Result<Option<usize>, Error<N::Error>> {
        let id = self.id(node);
        let slot = self
            .branch
            .slots
            .get(node)
            .ok_or(Error::UnknownNode { node: id })?;
        let at = slot.stamps.exact;
        if self.schema.is_input(node) {
            chain.push(Cause::Input { node: id, at });
            return Ok(None);
        }
        chain.push(Cause::Node { node: id, at });
        let mut newest: Option<(&Dep<K>, Stamp)> = None;
        for dep in slot.deps.iter() {
            let changed = self.changed_at(dep)?;
            if newest.is_none_or(|(_, best)| changed >= best) {
                newest = Some((dep, changed));
            }
        }
        let Some((newest, changed)) = newest else {
            return Ok(None);
        };
        // An async node that changed after everything it read changed by a
        // result or the clock, not by a read.
        if self.branch.obligations.get(node).is_some() && changed < at {
            return Ok(None);
        }
        let at = changed;
        match newest {
            Dep::Node { node, .. } => return Ok(Some(*node)),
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
        Ok(None)
    }

    /// When the target of `dep` last changed in a way `dep` would see.
    fn changed_at(&self, dep: &Dep<K>) -> Result<Stamp, Error<N::Error>> {
        Ok(match dep {
            Dep::Node { node, tolerant, .. } => self.change_stamp(*node, *tolerant),
            // A removed row keeps no stamp; its removal shows as the read.
            Dep::Row {
                source,
                key,
                read_at,
                ..
            } => {
                let rows = &self.source_state(*source)?.rows;
                let row = rows.get(key).map_err(Error::SourceRead)?;
                row.map_or(*read_at, |row| row.stamp())
            }
            Dep::Range {
                source, low, high, ..
            } => {
                let rows = self.range_summary(*source, low, high)?;
                rows.max_stamp().unwrap_or(Stamp::ZERO)
            }
        })
    }

    fn reading(&self, dep: &Dep<K>) -> Result<Reading<K>, Error<N::Error>> {
        Ok(match dep {
            Dep::Node {
                node,
                tolerant,
                seen,
            } => Reading::Node {
                node: self.id(*node),
                tolerant: *tolerant,
                seen: *seen,
                now: self.changed_at(dep)?,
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
                written_since: self
                    .written_since(*source, key, *read_at)?
                    .unwrap_or(AspectMask::ALL),
            },
            Dep::Range {
                source,
                low,
                high,
                seen,
            } => {
                let now = self.range_summary(*source, low, high)?;
                Reading::Range {
                    source: SourceId::new(*source),
                    low: low.clone(),
                    high: high.clone(),
                    rows_seen: seen.count(),
                    rows_now: now.count(),
                    newest_now: now.max_stamp(),
                }
            }
        })
    }
}
