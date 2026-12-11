//! Committing a batch: admit every write, then apply them together under
//! one stamp and walk the dirty cone once over everything they touched.
//! Admission reads the row snapshots and refuses with nothing applied;
//! applying cannot fail.

use std::collections::BTreeSet;

use worth_id::Stamp;

use crate::graph::asynchronous::AsyncWrites;
use crate::graph::batch::Batch;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::flags::Flags;
use crate::graph::hot::ChangeStamps;
use crate::graph::marks::Marks;
use crate::graph::node::NodeId;
use crate::graph::paged::Paged;
use crate::graph::report::{Invalidation, InvalidationCost};
use crate::graph::slot::Slot;
use crate::graph::source::ReaderStage;
use crate::graph::staging::Staged;
use crate::graph::Graph;
use crate::kernel::extend_cone;
use crate::Error;

/// The parts of a graph the dirty-cone walk updates.
struct Marking<'g, K, V> {
    slots: &'g Paged<Slot<K, V>>,
    dependents: &'g Paged<Paged<usize>>,
    subscribed: &'g Flags,
    marks: &'g mut Marks,
    eager_marked: &'g mut BTreeSet<usize>,
}

impl<K, V> Marking<'_, K, V> {
    /// Extends the dirty cone from `seeds` and reports it.
    fn mark(self, stamp: Stamp, seeds: &[usize], is_eager: impl Fn(usize) -> bool) -> Invalidation {
        let cone = extend_cone(self.dependents, self.subscribed, seeds, self.marks);
        self.eager_marked
            .extend(cone.entered.iter().copied().filter(|node| is_eager(*node)));
        let entered: Vec<NodeId> = cone
            .entered
            .iter()
            // The walk enters only live nodes, each of which has a slot.
            .map(|node| {
                let generation = self.slots.get(*node).map_or(0, |slot| slot.generation);
                NodeId::new(*node, generation)
            })
            .collect();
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

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Applies `batch` atomically at `stamp` and marks everything it may
    /// have changed. Refuses, with no effect, a stamp not newer than the
    /// revision, a clock moving backwards, a write to anything but an input
    /// or a known source, a row snapshot that contradicts its changes or
    /// cannot be read, or the end of an attempt that is not running.
    pub fn commit(
        &mut self,
        stamp: Stamp,
        batch: Batch<K, V, R, N>,
    ) -> Result<Invalidation, Error<N::Error>> {
        let staged = self.admit(stamp, &batch)?;
        self.branch.revision = stamp;
        self.branch.hydrated.forget();
        let mut seeds = std::mem::take(&mut self.branch.scratch.seeds);
        self.write(batch, staged, &mut seeds);
        let invalidation = self.mark_seeds(stamp, &seeds);
        seeds.clear();
        self.branch.scratch.seeds = seeds;
        self.assert_structure();
        Ok(invalidation)
    }

    /// Extends the dirty cone from `seeds`, which a write reached directly,
    /// and puts each of them on the frontier: the rest of the cone only
    /// may have changed, and is reached by a change or swept.
    pub(super) fn mark_seeds(&mut self, stamp: Stamp, seeds: &[usize]) -> Invalidation {
        let schema = &self.schema;
        let branch = &mut self.branch;
        let marking = Marking {
            slots: &branch.slots,
            dependents: branch.dependents.lists(),
            subscribed: &branch.subscribed,
            marks: &mut branch.marks,
            eager_marked: &mut branch.eager_marked,
        };
        let invalidation = marking.mark(stamp, seeds, |node| schema.is_eager(node));
        for &seed in seeds {
            if branch.marks[seed] {
                branch.frontier.push(seed);
            }
        }
        let hot = &branch.hot;
        let forwarded = |node: usize| hot.get(node).is_some_and(|hot| hot.forwarded);
        branch.frontier.bound(&branch.marks, forwarded);
        invalidation
    }

    fn admit(
        &self,
        stamp: Stamp,
        batch: &Batch<K, V, R, N>,
    ) -> Result<Vec<Staged<K>>, Error<N::Error>> {
        let revision = self.branch.revision;
        if stamp <= revision {
            return Err(Error::StaleStamp {
                current: revision,
                presented: stamp,
            });
        }
        if let Some(to) = batch.clock.filter(|to| *to < self.branch.clock) {
            return Err(Error::ClockRegressed {
                current: self.branch.clock,
                presented: to,
            });
        }
        for (input, _) in &batch.inputs {
            self.check(*input)?;
            if !self.schema.is_input(input.index()) {
                return Err(Error::NotAnInput { node: *input });
            }
        }
        self.admit_async(batch)?;
        self.admit_removals(&batch.removals)?;
        self.stage_rows(stamp, &batch.rows)
    }

    /// Applies every write of an admitted batch, collecting the nodes they
    /// may invalidate into `seeds`.
    fn write(&mut self, batch: Batch<K, V, R, N>, staged: Vec<Staged<K>>, seeds: &mut Vec<usize>) {
        for (input, value) in batch.inputs {
            self.write_input(input.index(), value, seeds);
        }
        for snapshot in batch.rows {
            // Admission refused every source this graph does not have.
            if let Some(state) = self.branch.sources.get_mut(snapshot.source.index()) {
                state.rows = snapshot.rows;
            }
        }
        let mut stage = ReaderStage::new();
        for change in staged {
            self.write_row(change, &mut stage, seeds);
        }
        stage.apply(&mut self.branch.sources);
        if let Some(to) = batch.clock {
            self.branch.clock = to;
        }
        let writes = AsyncWrites {
            completions: batch.completions,
            restores: batch.restores,
        };
        self.write_async(writes, seeds);
        let removed = !batch.removals.is_empty();
        for node in batch.removals {
            self.remove(node.index(), seeds);
        }
        self.wake_due(seeds);
        if removed {
            let schema = &self.schema;
            seeds.retain(|node| !schema.is_removed(*node));
        }
    }

    fn write_input(&mut self, input: usize, value: V, seeds: &mut Vec<usize>) {
        let revision = self.branch.revision;
        // Admission refused every input this graph does not have, so the
        // slot is always found; it is read first so an unchanged value
        // copies no shared page.
        let unchanged = |slot: &Slot<K, V>| slot.value.as_ref() == Some(&value);
        if self.branch.slots.get(input).is_none_or(unchanged) {
            return;
        }
        let Some(slot) = self.branch.slots.get_mut(input) else {
            return;
        };
        slot.value = Some(value);
        if let Some(hot) = self.branch.hot.get_mut(input) {
            hot.stamps = ChangeStamps::at(revision);
        }
        seeds.extend(self.branch.dependents.of(input));
    }

    /// Seeds the nodes a row change may invalidate: readers that consumed a
    /// written aspect (all of them if the row appeared or vanished), and
    /// every scanned range containing the key. The key's readers record
    /// the write, so a later check of their reads knows what it touched.
    fn write_row(&mut self, change: Staged<K>, stage: &mut ReaderStage<K>, seeds: &mut Vec<usize>) {
        let Staged {
            source,
            key,
            written,
            presence_changed,
        } = change;
        let revision = self.branch.revision;
        let sources = &self.branch.sources;
        if let Some(readers) = stage.existing(sources, source, &key) {
            readers.visit(written, presence_changed, |node| seeds.push(node));
            readers.record(written, presence_changed, revision);
        }
        // Admission refused every source this graph does not have.
        if let Some(state) = sources.get(source) {
            let Ok(_entered) = state.ranges.stab(&key, |(node, _), _, _| seeds.push(*node));
        }
    }

    /// Takes every wake due by the clock.
    fn wake_due(&mut self, seeds: &mut Vec<usize>) {
        while let Some((tick, node)) = self.branch.wakes.first() {
            if tick > self.branch.clock {
                break;
            }
            self.branch.wakes.remove((tick, node));
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.wake = None;
            }
            seeds.push(node);
        }
    }
}
