//! Committing a batch: admit every write, then apply them together under
//! one stamp and walk the dirty cone once over everything they touched.
//! Admission reads the row snapshots and refuses with nothing applied;
//! applying cannot fail.

use std::collections::BTreeSet;
use worth_ptree::RegionLaw;

use worth_id::Stamp;

use crate::graph::asynchronous::AsyncWrites;
use crate::graph::batch::Batch;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::flags::Flags;
use crate::graph::hot::{Brought, ChangeStamps};
use crate::graph::marks::Marks;
use crate::graph::node::NodeId;
use crate::graph::paged::Paged;
use crate::graph::regions::CrossedRead;
use crate::graph::report::{Invalidation, InvalidationCost};
use crate::graph::shadowed::Shadowed;
use crate::graph::slot::Slot;
use crate::graph::staging::Staged;
use crate::graph::Graph;
use crate::kernel::extend_cone;
use crate::{Error, StoreFault};

/// The parts of a graph the dirty-cone walk updates.
struct Marking<'g, K, V, G: RegionLaw> {
    slots: &'g Paged<Slot<K, V, G>>,
    dependents: &'g Paged<Paged<usize>>,
    subscribed: &'g Flags,
    marks: &'g mut Marks,
    eager_marked: &'g mut BTreeSet<usize>,
}

impl<K, V, G: RegionLaw> Marking<'_, K, V, G> {
    /// Extends the dirty cone from `seeds` and reports it.
    fn mark(
        self,
        stamp: Stamp,
        seeds: &[usize],
        is_eager: impl Fn(usize) -> bool,
    ) -> Invalidation<G> {
        let cone = extend_cone(self.dependents, self.subscribed, seeds, self.marks, None);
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
            crossed: Vec::new(),
            cost: InvalidationCost::from_fuel(&cone.fuel),
        }
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Applies `batch` atomically at `stamp` and marks everything it may
    /// have changed. Refuses, with no effect, a stamp not newer than the
    /// revision, a clock moving backwards, a write to anything but an input
    /// or a known source, a row snapshot that contradicts its changes or
    /// cannot be read, or the end of an attempt that is not running.
    pub fn commit(
        &mut self,
        stamp: Stamp,
        batch: Batch<K, V, R, N, G>,
    ) -> Result<Invalidation<G>, StoreFault<N::Error>> {
        let staged = self.admit(stamp, &batch)?;
        self.branch.scratch.refreshed.clear();
        self.branch.revision = stamp;
        self.branch.hydrated.forget();
        let mut seeds = std::mem::take(&mut self.branch.scratch.seeds);
        let crossed = self.write(batch, staged, &mut seeds);
        let mut invalidation = self.mark_seeds(stamp, &seeds);
        invalidation.crossed = crossed;
        seeds.clear();
        self.branch.scratch.seeds = seeds;
        self.assert_structure();
        Ok(invalidation)
    }

    /// Extends the dirty cone from `seeds`, which a write reached directly,
    /// and puts each of them on the frontier: the rest of the cone only
    /// may have changed, and is reached by a change or swept.
    pub(super) fn mark_seeds(&mut self, stamp: Stamp, seeds: &[usize]) -> Invalidation<G> {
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
        batch: &Batch<K, V, R, N, G>,
    ) -> Result<Vec<Staged<K>>, StoreFault<N::Error>> {
        let revision = self.branch.revision;
        if stamp <= revision {
            return Err(Error::StaleStamp {
                current: revision,
                presented: stamp,
            }
            .into());
        }
        if let Some(to) = batch.clock.filter(|to| *to < self.branch.clock) {
            return Err(Error::ClockRegressed {
                current: self.branch.clock,
                presented: to,
            }
            .into());
        }
        for (input, _) in &batch.inputs {
            self.check(*input)?;
            if !self.schema.is_input(input.index()) {
                return Err(Error::NotAnInput { node: *input }.into());
            }
        }
        self.admit_async(batch)?;
        self.admit_removals(&batch.removals)?;
        self.admit_crossings(&batch.crossings)?;
        self.stage_rows(stamp, &batch.rows)
    }

    /// Applies every write of an admitted batch, collecting the nodes they
    /// may invalidate into `seeds`. Answers the region reads it crossed.
    fn write(
        &mut self,
        batch: Batch<K, V, R, N, G>,
        staged: Vec<Staged<K>>,
        seeds: &mut Vec<usize>,
    ) -> Vec<CrossedRead<G>> {
        for (input, value) in batch.inputs {
            self.write_input(input.index(), value, seeds);
        }
        let mut shadowed = Shadowed::new();
        for snapshot in batch.rows {
            let source = snapshot.source.index();
            // Admission refused every source this graph does not have.
            if let Some(state) = self.branch.sources.get_mut(source) {
                let before = std::mem::replace(&mut state.rows, snapshot.rows);
                shadowed.replaced(source, before);
            }
        }
        for change in staged {
            self.write_row(change, seeds, &mut shadowed);
        }
        self.resummarize(shadowed, seeds);
        let mut crossed = self.cross(batch.crossings, seeds);
        if let Some(to) = batch.clock {
            self.branch.clock = to;
        }
        let writes = AsyncWrites {
            completions: batch.completions,
        };
        self.write_async(writes, seeds);
        let removed = !batch.removals.is_empty();
        for node in batch.removals {
            self.remove(node.index(), seeds);
        }
        self.wake_due(seeds);
        if removed {
            let schema = &self.schema;
            crossed.retain(|(node, _)| !schema.is_removed(node.index()));
            seeds.retain(|node| !schema.is_removed(*node));
            self.branch
                .scratch
                .refreshed
                .retain(|node| !schema.is_removed(*node));
        }
        crossed
    }

    fn write_input(&mut self, input: usize, value: V, seeds: &mut Vec<usize>) {
        let revision = self.branch.revision;
        // Admission refused every input this graph does not have, so the
        // slot is always found; it is read first so an unchanged value
        // copies no shared page.
        let unchanged = |slot: &Slot<K, V, G>| slot.value.as_ref() == Some(&value);
        if self.branch.slots.get(input).is_none_or(unchanged) {
            return;
        }
        let Some(slot) = self.branch.slots.get_mut(input) else {
            return;
        };
        slot.value = Some(value);
        if let Some(hot) = self.branch.hot.get_mut(input) {
            hot.stamps = ChangeStamps::at(revision);
            hot.brought = Brought::default();
        }
        seeds.extend(self.branch.dependents.of(input));
    }

    /// Seeds the nodes a row change may invalidate: the key's readers and
    /// every scanned range containing it. A produced key's row is shadowed
    /// by its producer, which every reader of it reads instead, so writing
    /// it seeds nothing; the ranges containing it are noted in `shadowed`.
    fn write_row(
        &self,
        change: Staged<K>,
        seeds: &mut Vec<usize>,
        shadowed: &mut Shadowed<K, R, N>,
    ) {
        let Staged { source, key } = change;
        // Admission refused every source this graph does not have.
        let Some(state) = self.branch.sources.get(source) else {
            return;
        };
        if state.producer_of(&key).is_some() {
            let Ok(_entered) = state.ranges.stab(&key, |(node, ordinal), _, _| {
                shadowed.fell_in(*node, *ordinal)
            });
            return;
        }
        state.readers_at(&key, |node, _| seeds.push(node));
    }

    /// Takes every wake due by the clock.
    fn wake_due(&mut self, seeds: &mut Vec<usize>) {
        while let Some((tick, node)) = self.branch.wakes.first() {
            if tick > self.branch.clock {
                break;
            }
            let now = self.branch.clock;
            let mut next = None;
            if let Some(o) = self.branch.obligations.get(node) {
                if o.record.expired(now)
                    || o.record.due(now).is_some()
                    || o.view.effective(now) != o.view
                {
                    std::sync::Arc::make_mut(&mut self.branch.obligations).track(node);
                }
                // A lazy gate can stay dirty until read. Keep the later
                // obligation alarm live without evaluating the gate.
                if self.branch.dependents.of(node).next().is_some() {
                    next = o.record.wake(now).filter(|wake| *wake > now);
                }
            }
            self.retime(node, next);
            seeds.push(node);
        }
    }
}
