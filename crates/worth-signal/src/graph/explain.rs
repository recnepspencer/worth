//! Explaining a node from what the graph already records: the reads of its
//! last evaluation and the `(RecoveryEpoch, CommitSeq)` stamps at which
//! each thing it read last changed.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_ptree::RegionLaw;

use worth_id::Stamp;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::regions::NoRegions;
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::{Error, StoreFault};

/// Where a node read occurred in the declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadRole {
    Predicate,
    Boundary,
    Body,
}

// v2-guard: plain-data
/// One read of a node's last evaluation, beside what its target holds now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reading<K, G: RegionLaw = NoRegions> {
    Node {
        role: ReadRole,
        node: NodeId,
        observed: bool,
        seen: Stamp,
        now: Stamp,
    },
    /// The row at `key`: its stamp when read and now, `None` if absent.
    Row {
        source: SourceId,
        key: K,
        seen: Option<Stamp>,
        now: Option<Stamp>,
    },
    Range {
        source: SourceId,
        low: K,
        high: K,
        part: Option<K>,
        rows_seen: u64,
        rows_now: u64,
        newest_now: Option<Stamp>,
    },
    /// A region, read whether or not a row lay in it.
    Region {
        source: SourceId,
        region: Arc<G::Region>,
    },
}

// v2-guard: plain-data
/// A node's state and the reads it rests on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Explanation<K, G: RegionLaw = NoRegions> {
    pub node: NodeId,
    pub input: bool,
    pub current: bool,
    /// When the output last changed in full and under its projection.
    pub changed_at: Stamp,
    pub observed_changed_at: Stamp,
    /// A closed predicate or a held upstream limits the value to display.
    pub held: bool,
    pub readings: Vec<Reading<K, G>>,
}

// v2-guard: plain-data
/// One link of a chain of changes, newest first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cause<K, G: RegionLaw = NoRegions> {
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
    /// A row crossed this region at `at`, and no stamped read explains the
    /// output better.
    Region {
        source: SourceId,
        region: Arc<G::Region>,
        at: Stamp,
    },
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Gate operands are an ordered prefix, even if the body reads the same node.
    pub(super) fn read_role(&self, node: usize, at: usize) -> ReadRole {
        let Some(spec) = self.schema.derived(node) else {
            return ReadRole::Body;
        };
        let predicate = spec.predicate.is_some();
        if predicate && at == 0 {
            ReadRole::Predicate
        } else if at == usize::from(predicate)
            && matches!(spec.temporal, Some(super::node::Timing::At(..)))
        {
            ReadRole::Boundary
        } else {
            ReadRole::Body
        }
    }

    pub fn explain(&self, node: NodeId) -> Result<Explanation<K, G>, StoreFault<N::Error>> {
        self.check(node)?;
        let slot = self
            .branch
            .slots
            .get(node.index())
            .ok_or(Error::UnknownNode { node })?;
        let readings = slot
            .deps
            .observed()
            .enumerate()
            .map(|(at, dep)| self.reading(&dep, self.read_role(node.index(), at)))
            .collect::<Result<_, _>>()?;
        Ok(Explanation {
            node,
            input: self.schema.is_input(node.index()),
            current: !self.branch.marks[node.index()],
            changed_at: self.stamps(node.index()).exact,
            observed_changed_at: self.stamps(node.index()).observed,
            held: slot.held,
            readings,
        })
    }

    /// Why `node` last changed: the chain from it, through the most recent
    /// change among the reads of each link, down to the write that started
    /// it.
    pub fn why_changed(&self, node: NodeId) -> Result<Vec<Cause<K, G>>, StoreFault<N::Error>> {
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
        chain: &mut Vec<Cause<K, G>>,
    ) -> Result<Option<usize>, StoreFault<N::Error>> {
        let id = self.id(node);
        let slot = self
            .branch
            .slots
            .get(node)
            .ok_or(Error::UnknownNode { node: id })?;
        let at = self.stamps(node).exact;
        if self.schema.is_input(node) {
            chain.push(Cause::Input { node: id, at });
            return Ok(None);
        }
        chain.push(Cause::Node { node: id, at });
        // A read stamped after the output did not change it with that write,
        // but the write hid whatever stamp the read held before.
        let mut newest: Option<(Dep<K, G>, Stamp)> = None;
        let mut later: Option<(Dep<K, G>, Stamp)> = None;
        for dep in slot.deps.observed() {
            if matches!(&*dep, Dep::Region { .. }) {
                continue;
            }
            let changed = self.changed_at(&dep)?;
            let best = if changed > at {
                &mut later
            } else {
                &mut newest
            };
            if best.as_ref().is_none_or(|(_, best)| changed >= *best) {
                *best = Some((dep.into_owned(), changed));
            }
        }
        let evidence = slot.crossings.as_deref();
        if let Some(crossed) = evidence.and_then(|kept| kept.published.as_ref()) {
            if (newest.as_ref()).is_none_or(|(_, changed)| *changed < crossed.at) {
                // A hidden stamp may lie between the crossing and the output.
                if later.is_none() || crossed.at == at {
                    chain.push(Cause::Region {
                        source: crossed.source,
                        region: Arc::clone(&crossed.region),
                        at: crossed.at,
                    });
                }
                return Ok(None);
            }
        } else if (newest.as_ref()).is_none_or(|(_, changed)| *changed < at) {
            // Nothing else changed with the output, so a read written again
            // since is the likelier cause than one that stood before.
            newest = later.or(newest);
        }
        let Some((newest, changed)) = newest else {
            return Ok(None);
        };
        // Only a read that changed with the output surely explains one whose
        // crossings this graph never saw.
        if evidence.is_some_and(|kept| kept.unseen) && changed != at {
            return Ok(None);
        }
        // An async node that changed after everything it read changed by a
        // result or the clock, not by a read.
        if self.branch.obligations.get(node).is_some() && changed < at {
            return Ok(None);
        }
        let at = changed;
        match &newest {
            Dep::Node { node, .. } => return Ok(Some(*node)),
            // Its own link was pushed above.
            Dep::Region { .. } => {}
            Dep::Row { source, key, .. } => {
                chain.push(Cause::Row {
                    source: SourceId::new(*source),
                    key: key.clone(),
                    at,
                });
            }
            Dep::Range { source, keys, .. } => {
                let (low, high) = (keys.low.clone(), keys.high.clone());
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
    fn changed_at(&self, dep: &Dep<K, G>) -> Result<Stamp, StoreFault<N::Error>> {
        Ok(match dep {
            Dep::Node { node, observed, .. } => self.change_stamp(*node, *observed),
            // A removed row keeps no stamp; its removal shows as the read.
            Dep::Row { source, key, seen } => self
                .row_stamp(*source, key)?
                .or(*seen)
                .unwrap_or(Stamp::ZERO),
            Dep::Range { source, keys, .. } => {
                let rows = self.range_summary(*source, &keys.low, &keys.high)?;
                rows.max_stamp().unwrap_or(Stamp::ZERO)
            }
            // A crossing leaves no stamp of its own.
            Dep::Region { .. } => Stamp::ZERO,
        })
    }

    fn reading(
        &self,
        dep: &Dep<K, G>,
        role: ReadRole,
    ) -> Result<Reading<K, G>, StoreFault<N::Error>> {
        Ok(match dep {
            Dep::Node {
                node,
                observed,
                seen,
            } => Reading::Node {
                role,
                node: self.id(*node),
                observed: *observed,
                seen: *seen,
                now: self.changed_at(dep)?,
            },
            Dep::Row { source, key, seen } => Reading::Row {
                source: SourceId::new(*source),
                key: key.clone(),
                seen: *seen,
                now: self.row_stamp(*source, key)?,
            },
            Dep::Region { source, region } => Reading::Region {
                source: SourceId::new(*source),
                region: Arc::clone(region),
            },
            Dep::Range { source, keys, seen } => {
                let now = self.range_summary(*source, &keys.low, &keys.high)?;
                Reading::Range {
                    source: SourceId::new(*source),
                    low: keys.low.clone(),
                    high: keys.high.clone(),
                    part: keys.part.clone(),
                    rows_seen: seen.count(),
                    rows_now: now.count(),
                    newest_now: now.max_stamp(),
                }
            }
        })
    }
}
