//! Bringing dirty nodes up to date: eagerly by draining the push-on-change
//! frontier, or on demand one node and what it reads at a time.
//!
//! Eager settlement visits only the dirty nodes some change reached, lowest
//! advisory height first (see [`schedule`](super::schedule)). A level's
//! nodes evaluate through [`Work::map_ordered`] against the graph as the
//! previous level left it, so they may run in parallel; their outcomes then
//! apply serially in node order. A node whose evaluation finds an upstream
//! node not yet settled, because it now reads something new or its height
//! was too low, is pulled serially instead and raised above that node.
//! Every step depends only on the graph, never on how the work was
//! scheduled, so every policy settles to the same graph with the same
//! ledger.
//!
//! A row read that fails refuses the whole settlement: the journal puts
//! every node it settled back as it was, so no output derived from a
//! partly read snapshot survives the call.

use std::collections::BTreeSet;

use worth_exec::{ChargedBytes, Work};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Buffers;
use crate::graph::evaluate::Interrupt;
use crate::graph::report::SettleReport;
use crate::graph::Graph;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Brings every dirty eager node up to date, atomically with respect to
    /// readers: no node evaluates before everything it reads has settled,
    /// and only a node some change reached evaluates at all. A dirty node no
    /// change reached is cleared unevaluated, every read it recorded still
    /// holding; [`SettleReport::swept`] counts them.
    ///
    /// Charges one work unit per evaluation attempt. A cancelled or
    /// exhausted `work` stops between levels with every settled node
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
        let savepoint = self.savepoint();
        let result =
            self.with_scratch(|graph, buffers| graph.settle_frontier(work, &mut report, buffers));
        let result = self.conclude(savepoint, result);
        self.assert_structure();
        result?;
        if self.branch.obligations.owes_commands() {
            // Charge once, at driver handoff. A stopped caller leaves the
            // commands queued for the next settlement.
            work.charge(self.branch.obligations.starts(), ChargedBytes::ZERO)?;
            report.commands =
                std::sync::Arc::make_mut(&mut self.branch.obligations).take_commands();
        }
        Ok(report)
    }

    /// Lends `scope` the branch's settlement buffers and takes them back
    /// emptied, whatever the scope returns: a warm settlement reuses every
    /// buffer's capacity and allocates none of them.
    pub(super) fn with_scratch<T>(
        &mut self,
        scope: impl FnOnce(&mut Self, &mut Buffers) -> T,
    ) -> T {
        let mut buffers = std::mem::take(&mut self.branch.scratch.buffers);
        let result = scope(self, &mut buffers);
        buffers.clear();
        self.branch.scratch.buffers = buffers;
        result
    }

    /// Settles `root` and, first, every dirty node its evaluation turns out
    /// to read, using `stack` as the pull stack.
    pub(super) fn pull(
        &mut self,
        root: usize,
        work: &Work,
        report: &mut SettleReport<V>,
        stack: &mut Vec<usize>,
    ) -> Result<(), Error<N::Error>> {
        stack.push(root);
        let result = self.pull_stack(work, report, stack);
        stack.clear();
        result
    }

    /// Settles the top of `stack` until it is empty, pushing each dirty
    /// node an evaluation turns out to need first. When a needed node
    /// leaves the stack its height is final, so the node waiting on it is
    /// raised above it then. Needing a node already on the stack is a
    /// cycle, refused deterministically.
    fn pull_stack(
        &mut self,
        work: &Work,
        report: &mut SettleReport<V>,
        stack: &mut Vec<usize>,
    ) -> Result<(), Error<N::Error>> {
        let mut on_stack: BTreeSet<usize> = stack.iter().copied().collect();
        while let Some(&top) = stack.last() {
            if !self.branch.marks[top] {
                self.leave(top, stack, &mut on_stack);
                continue;
            }
            work.charge(1, ChargedBytes::ZERO)?;
            match self.evaluate(top, None) {
                Ok(outcome) => {
                    self.apply(top, outcome, report)?;
                    self.leave(top, stack, &mut on_stack);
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

    /// Pops settled `top` and raises the node that was waiting on it.
    fn leave(&mut self, top: usize, stack: &mut Vec<usize>, on_stack: &mut BTreeSet<usize>) {
        stack.pop();
        on_stack.remove(&top);
        if let Some(&waiting) = stack.last() {
            self.raise_height(waiting, top);
        }
    }
}
