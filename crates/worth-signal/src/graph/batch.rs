//! Atomic batches: every write of one commit applied together under one
//! stamp, then one dirty-cone walk over everything they touched. Writes are
//! inputs, rows, the clock, and the ends of async attempts.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::Stamp;
use worth_ptree::Edit;

use crate::graph::aspect::AspectMask;
use crate::graph::asynchronous::AsyncWrites;
use crate::graph::node::NodeId;
use crate::graph::report::{Invalidation, InvalidationCost};
use crate::graph::slot::{ChangeStamps, Kind};
use crate::graph::source::{Row, SourceId};
use crate::graph::Graph;
use crate::kernel::extend_cone;
use crate::obligation::{AttemptId, Completion, ObligationParts};
use crate::time::Tick;
use crate::Error;

/// Writes one commit applies together. Within a batch a later write to the
/// same input or row wins.
pub struct Batch<K, V> {
    inputs: Vec<(NodeId, V)>,
    rows: Vec<(SourceId, K, Option<(V, AspectMask)>)>,
    pub(crate) clock: Option<Tick>,
    pub(crate) completions: Vec<(NodeId, AttemptId, Completion<V>)>,
    pub(crate) restores: Vec<ObligationParts<V>>,
}

impl<K, V> Default for Batch<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> Batch<K, V> {
    pub fn new() -> Self {
        Self {
            inputs: Vec::new(),
            rows: Vec::new(),
            clock: None,
            completions: Vec::new(),
            restores: Vec::new(),
        }
    }

    /// Sets an input node.
    pub fn set(&mut self, input: NodeId, value: V) -> &mut Self {
        self.inputs.push((input, value));
        self
    }

    /// Writes the row at `key`, declaring which aspects of it the write
    /// changed; [`AspectMask::ALL`], or an empty mask, rewrites the whole row.
    pub fn put(&mut self, source: SourceId, key: K, value: V, aspects: AspectMask) -> &mut Self {
        let aspects = if aspects.is_empty() {
            AspectMask::ALL
        } else {
            aspects
        };
        self.rows.push((source, key, Some((value, aspects))));
        self
    }

    pub fn remove(&mut self, source: SourceId, key: K) -> &mut Self {
        self.rows.push((source, key, None));
        self
    }

    /// Moves the clock forward to `to`, waking gated nodes due by then.
    pub fn advance_clock(&mut self, to: Tick) -> &mut Self {
        self.clock = Some(to);
        self
    }

    /// Reports how `attempt` of async node `node` ended. The commit is
    /// refused unless `attempt` is the one running then: the result of an
    /// attempt the node has moved past is never taken.
    pub fn complete(
        &mut self,
        node: NodeId,
        attempt: AttemptId,
        completion: Completion<V>,
    ) -> &mut Self {
        self.completions.push((node, attempt, completion));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
            && self.rows.is_empty()
            && self.clock.is_none()
            && self.completions.is_empty()
            && self.restores.is_empty()
    }
}

/// The parts of a graph the dirty-cone walk updates, apart from its
/// value types.
struct Marking<'g> {
    dependents: &'g [Vec<usize>],
    subscribed: &'g [bool],
    marks: &'g mut Vec<bool>,
    eager_marked: &'g mut BTreeSet<usize>,
}

impl Marking<'_> {
    /// Extends the dirty cone from `seeds` and reports it.
    fn mark(self, stamp: Stamp, seeds: &[usize], is_eager: &dyn Fn(usize) -> bool) -> Invalidation {
        let cone = extend_cone(self.dependents, self.subscribed, seeds, self.marks);
        self.eager_marked
            .extend(cone.entered.iter().copied().filter(|node| is_eager(*node)));
        let entered: Vec<NodeId> = cone.entered.iter().map(|node| NodeId::new(*node)).collect();
        let woken = entered
            .iter()
            .copied()
            .filter(|node| self.subscribed[node.index()])
            .collect();
        Invalidation {
            stamp,
            entered,
            woken,
            cost: InvalidationCost::from_fuel(&cone.fuel),
        }
    }
}

/// A row's fate within one batch: its final value, the aspects any of its
/// writes declared, and whether it was removed along the way.
struct RowFate<V> {
    value: Option<V>,
    aspects: AspectMask,
    removed: bool,
}

impl<K, V> Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    /// Applies `batch` atomically at `stamp` and marks everything it may
    /// have changed. Refuses, with no effect, a stamp not newer than the
    /// revision, a clock moving backwards, a write to anything but an input
    /// or a known source, or the end of an attempt that is not running.
    pub fn commit(&mut self, stamp: Stamp, batch: Batch<K, V>) -> Result<Invalidation, Error> {
        self.admit(stamp, &batch)?;
        self.revision = stamp;
        let mut seeds = std::mem::take(&mut self.scratch.seeds);
        self.write(batch, &mut seeds);
        let nodes = &self.nodes;
        let marking = Marking {
            dependents: &self.dependents,
            subscribed: &self.subscribed,
            marks: &mut self.marks,
            eager_marked: &mut self.eager_marked,
        };
        let invalidation = marking.mark(stamp, &seeds, &|node| nodes[node].is_eager());
        seeds.clear();
        self.scratch.seeds = seeds;
        self.assert_structure();
        Ok(invalidation)
    }

    /// Applies every write of an admitted batch, collecting the nodes they
    /// may invalidate into `seeds`.
    fn write(&mut self, batch: Batch<K, V>, seeds: &mut Vec<usize>) {
        for (input, value) in batch.inputs {
            self.write_input(input.index(), value, seeds);
        }
        for (source, fates) in Self::row_fates(batch.rows) {
            self.write_rows(source, fates, seeds);
        }
        if let Some(to) = batch.clock {
            self.clock = to;
        }
        let writes = AsyncWrites {
            completions: batch.completions,
            restores: batch.restores,
        };
        self.write_async(writes, seeds);
        self.wake_due(seeds);
    }

    fn admit(&self, stamp: Stamp, batch: &Batch<K, V>) -> Result<(), Error> {
        if stamp <= self.revision {
            return Err(Error::StaleStamp {
                current: self.revision,
                presented: stamp,
            });
        }
        if let Some(to) = batch.clock.filter(|to| *to < self.clock) {
            return Err(Error::ClockRegressed {
                current: self.clock,
                presented: to,
            });
        }
        for (input, _) in &batch.inputs {
            if !matches!(self.slot(*input)?.kind, Kind::Input) {
                return Err(Error::NotAnInput { node: *input });
            }
        }
        for (source, _, _) in &batch.rows {
            if source.index() >= self.sources.len() {
                return Err(Error::UnknownSource { source: *source });
            }
        }
        self.admit_async(batch)
    }

    fn write_input(&mut self, input: usize, value: V, seeds: &mut Vec<usize>) {
        let slot = &mut self.nodes[input];
        if slot.value.as_ref() == Some(&value) {
            return;
        }
        slot.value = Some(value);
        slot.stamps = ChangeStamps {
            exact: self.revision,
            tolerant: self.revision,
        };
        seeds.extend_from_slice(&self.dependents[input]);
    }

    /// Each source's rows with their final fate, folded in write order.
    fn row_fates(
        rows: Vec<(SourceId, K, Option<(V, AspectMask)>)>,
    ) -> BTreeMap<usize, BTreeMap<K, RowFate<V>>> {
        let mut fates: BTreeMap<usize, BTreeMap<K, RowFate<V>>> = BTreeMap::new();
        for (source, key, write) in rows {
            let fate = fates
                .entry(source.index())
                .or_default()
                .entry(key)
                .or_insert(RowFate {
                    value: None,
                    aspects: AspectMask::EMPTY,
                    removed: false,
                });
            match write {
                Some((value, aspects)) => {
                    fate.value = Some(value);
                    fate.aspects = fate.aspects.union(aspects);
                }
                None => {
                    fate.value = None;
                    fate.removed = true;
                }
            }
        }
        fates
    }

    fn write_rows(
        &mut self,
        source: usize,
        fates: BTreeMap<K, RowFate<V>>,
        seeds: &mut Vec<usize>,
    ) {
        let stamp = self.revision;
        let mut edits = Vec::new();
        for (key, fate) in fates {
            let Ok(existing) = self.sources[source].rows.get(&key);
            let (written, presence_changed) = match (existing, fate.value) {
                (None, None) => continue,
                (Some(_), None) => {
                    edits.push(Edit::Remove(key.clone()));
                    (AspectMask::ALL, true)
                }
                (None, Some(value)) => {
                    edits.push(Edit::Put(key.clone(), Row::created(value, stamp)));
                    (AspectMask::ALL, true)
                }
                (Some(row), Some(value)) => {
                    if row.value == value && !fate.removed {
                        continue;
                    }
                    let aspects = if fate.removed {
                        AspectMask::ALL
                    } else {
                        fate.aspects
                    };
                    edits.push(Edit::Put(key.clone(), row.rewritten(value, aspects, stamp)));
                    (aspects, false)
                }
            };
            self.seed_readers(source, &key, written, presence_changed, seeds);
        }
        let Ok(rows) = self.sources[source].rows.edit_batch(edits);
        self.sources[source].rows = rows;
    }

    /// The nodes whose reads of `key` a write may invalidate: readers that
    /// consumed a written aspect (all of them if the row appeared or
    /// vanished), and every scanned range containing the key.
    fn seed_readers(
        &self,
        source: usize,
        key: &K,
        written: AspectMask,
        presence_changed: bool,
        seeds: &mut Vec<usize>,
    ) {
        let source = &self.sources[source];
        if let Some(readers) = source.readers.get(key) {
            readers.visit(written, presence_changed, |node| seeds.push(node));
        }
        let Ok(_entered) = source.ranges.stab(key, |(node, _), _, _| seeds.push(*node));
    }

    /// Takes every wake due by the clock.
    fn wake_due(&mut self, seeds: &mut Vec<usize>) {
        while let Some(&(tick, node)) = self.wakes.first() {
            if tick > self.clock {
                break;
            }
            self.wakes.pop_first();
            self.nodes[node].wake = None;
            seeds.push(node);
        }
    }
}
