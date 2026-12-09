//! Bringing dirty nodes up to date: eagerly in topological waves, or on
//! demand one node and what it reads at a time.
//!
//! A wave is every dirty eager node none of whose recorded upstream nodes is
//! still waiting. Its nodes evaluate through [`Work::map_ordered`] against
//! the graph as the previous wave left it, so they may run in parallel; their
//! outcomes then apply serially in node order. A node whose evaluation finds
//! an upstream node not yet settled, because it now reads something new, is
//! pulled serially instead. Every step depends only on the graph, never on
//! how the work was scheduled, so every policy settles to the same graph
//! with the same ledger.
//!
//! A row read that fails refuses the whole settlement: the journal puts
//! every node it settled back as it was, so no output derived from a
//! partly read snapshot survives the call.

use std::collections::{BTreeMap, BTreeSet};

use worth_exec::{ChargedBytes, Work};
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::dependency::Dep;
use crate::graph::evaluate::Interrupt;
use crate::graph::report::SettleReport;
use crate::graph::Graph;
use crate::Error;

/// Dirty eager nodes and, for each, how many of the nodes it last read are
/// dirty eager nodes still to settle.
struct Waves {
    waiting: BTreeMap<usize, usize>,
    downstream: BTreeMap<usize, Vec<usize>>,
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Brings every dirty eager node up to date, atomically with respect to
    /// readers: no node evaluates before everything it reads has settled.
    ///
    /// Charges one work unit per evaluation attempt. A cancelled or
    /// exhausted `work` stops between waves with every settled node
    /// consistent; the rest stay dirty for the next call.
    ///
    /// A row snapshot that cannot be read refuses the call with
    /// [`Error::SourceRead`] and leaves every node exactly as it was before
    /// it: no output, read, mark or obligation it settled survives.
    ///
    /// The report carries every command owed to the host since the last
    /// settlement; a stopped settlement keeps them for the next.
    pub fn settle_eager(&mut self, work: &Work) -> Result<SettleReport<V>, Error<N::Error>> {
        let mut report = SettleReport::default();
        // Every dirty eager node may change: one allocation, sized once.
        report.changed.reserve(self.branch.eager_marked.len());
        let mut ready = std::mem::take(&mut self.branch.scratch.ready);
        let mut settled = std::mem::take(&mut self.branch.scratch.settled);
        let savepoint = self.savepoint();
        let result = self
            .settle_waves(work, &mut report, &mut ready, &mut settled)
            .map(|()| self.settle_restored_waits());
        let result = self.conclude(savepoint, result);
        ready.clear();
        settled.clear();
        (self.branch.scratch.ready, self.branch.scratch.settled) = (ready, settled);
        self.assert_structure();
        result?;
        if self.branch.obligations.owes_commands() {
            report.commands =
                std::sync::Arc::make_mut(&mut self.branch.obligations).take_commands();
        }
        Ok(report)
    }

    /// Settles wave after wave, reusing `ready` and `settled` as the queue
    /// of the next wave and the nodes the last one settled.
    fn settle_waves(
        &mut self,
        work: &Work,
        report: &mut SettleReport<V>,
        ready: &mut Vec<usize>,
        settled: &mut Vec<usize>,
    ) -> Result<(), Error<N::Error>> {
        work.checkpoint()?;
        let mut waves = self.plan_waves();
        ready.extend(
            waves
                .waiting
                .iter()
                .filter(|(_, count)| **count == 0)
                .map(|(node, _)| *node),
        );
        while !ready.is_empty() {
            // A failed evaluation fails the wave before anything of it
            // applies: no pull for an earlier node may retry the read and
            // hide the failure. `None` is a node blocked on a new read.
            let outcomes = work.map_ordered(ready, |piece, node| {
                piece.charge(1, ChargedBytes::ZERO)?;
                match self.evaluate(*node) {
                    Ok(outcome) => Ok(Some(outcome)),
                    Err(Interrupt::Blocked(_)) => Ok(None),
                    Err(Interrupt::Failed(error)) => Err(error),
                }
            })?;
            settled.clear();
            for (node, outcome) in ready.iter().zip(outcomes) {
                // A pull for an earlier node of this wave may have settled it.
                if !self.branch.marks[*node] {
                    continue;
                }
                match outcome {
                    Some(outcome) => {
                        self.apply(*node, outcome, report);
                        settled.push(*node);
                    }
                    None => self.pull(*node, work, report, settled)?,
                }
            }
            ready.clear();
            waves.release(settled, ready);
            ready.retain(|node| self.branch.marks[*node]);
        }
        while let Some(&node) = self.branch.eager_marked.first() {
            self.pull(node, work, report, settled)?;
        }
        Ok(())
    }

    fn plan_waves(&self) -> Waves {
        let mut waves = Waves {
            waiting: BTreeMap::new(),
            downstream: BTreeMap::new(),
        };
        let mut upstream = Vec::new();
        for &node in &self.branch.eager_marked {
            upstream.clear();
            upstream.extend(
                self.branch
                    .slots
                    .get(node)
                    .into_iter()
                    .flat_map(|slot| slot.deps.iter())
                    .filter_map(|dep| match dep {
                        Dep::Node { node: upstream, .. }
                            if self.branch.eager_marked.contains(upstream) =>
                        {
                            Some(*upstream)
                        }
                        Dep::Node { .. } | Dep::Row { .. } | Dep::Range { .. } => None,
                    }),
            );
            upstream.sort_unstable();
            upstream.dedup();
            waves.waiting.insert(node, upstream.len());
            for &upstream in &upstream {
                waves.downstream.entry(upstream).or_default().push(node);
            }
        }
        waves
    }

    /// Settles `root` and, first, every dirty node its evaluation turns out
    /// to read, appending each node settled to `settled`.
    pub(crate) fn pull(
        &mut self,
        root: usize,
        work: &Work,
        report: &mut SettleReport<V>,
        settled: &mut Vec<usize>,
    ) -> Result<(), Error<N::Error>> {
        let mut stack = std::mem::take(&mut self.branch.scratch.stack);
        stack.push(root);
        let result = self.pull_stack(work, report, settled, &mut stack);
        stack.clear();
        self.branch.scratch.stack = stack;
        result
    }

    /// Settles the top of `stack` until it is empty, pushing each dirty
    /// node an evaluation turns out to need first.
    fn pull_stack(
        &mut self,
        work: &Work,
        report: &mut SettleReport<V>,
        settled: &mut Vec<usize>,
        stack: &mut Vec<usize>,
    ) -> Result<(), Error<N::Error>> {
        let mut on_stack: BTreeSet<usize> = stack.iter().copied().collect();
        while let Some(&top) = stack.last() {
            if !self.branch.marks[top] {
                stack.pop();
                on_stack.remove(&top);
                continue;
            }
            work.charge(1, ChargedBytes::ZERO)?;
            match self.evaluate(top) {
                Ok(outcome) => {
                    self.apply(top, outcome, report);
                    settled.push(top);
                    stack.pop();
                    on_stack.remove(&top);
                }
                Err(Interrupt::Blocked(upstream)) => {
                    if !on_stack.insert(upstream) {
                        return Err(Error::Cycle {
                            node: self.id(upstream),
                        });
                    }
                    stack.push(upstream);
                }
                Err(Interrupt::Failed(error)) => return Err(error),
            }
        }
        Ok(())
    }
}

impl Waves {
    /// Records that `settled` nodes are done and appends the nodes that
    /// thereby stopped waiting to `ready`, in node order.
    fn release(&mut self, settled: &[usize], ready: &mut Vec<usize>) {
        for node in settled {
            self.waiting.remove(node);
            for downstream in self.downstream.remove(node).unwrap_or_default() {
                if let Some(count) = self.waiting.get_mut(&downstream) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(downstream);
                    }
                }
            }
        }
        ready.sort_unstable();
    }
}
