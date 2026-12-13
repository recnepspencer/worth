//! Push-on-change eager settlement: drain the frontier by advisory height,
//! then sweep what no change reached.
//!
//! A commit marks the whole dirty cone, which is only what *may* have
//! changed. Settlement visits just the frontier (see
//! [`frontier`](super::frontier)): a dirty eager node there evaluates, and
//! if its output moves past early cutoff its dirty readers join the
//! frontier; a dirty lazy node there is not evaluated, but its dirtiness is
//! pushed on to its readers once and it stays dirty until read. When the
//! frontier is empty, every dirty eager node left was reached by no change:
//! each of its reads still holds, so its mark is cleared with no
//! evaluation, and so is the mark of every dirty lazy node above it that no
//! change reached either, which keeps the dirty cone closed under readers.

use worth_exec::{ChargedBytes, Work};

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Buffers;
use crate::graph::dependency::Dep;
use crate::graph::evaluate::Interrupt;
use crate::graph::frontier::Levels;
use crate::graph::report::SettleReport;
use crate::graph::Graph;
use crate::time::TemporalState;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Drains the frontier, then sweeps. Work running out leaves every node
    /// not yet visited on the frontier for the next call.
    pub(super) fn settle_frontier(
        &mut self,
        work: &Work,
        report: &mut SettleReport<V>,
        buffers: &mut Buffers,
    ) -> Result<(), Error<N::Error>> {
        work.checkpoint()?;
        let mut fed = 0;
        let result = self
            .drain_frontier(work, report, buffers, &mut fed)
            .and_then(|()| self.settle_waits());
        match &result {
            Ok(()) => {
                self.branch.frontier.clear();
                self.sweep(report, &mut buffers.stack);
            }
            Err(Error::Work(_)) => {
                let Buffers { ready, levels, .. } = buffers;
                let unvisited = ready.drain(..).chain(levels.drain());
                self.branch.frontier.keep_since(fed, unvisited);
            }
            // A refusal puts the frontier back as it was.
            Err(_) => {}
        }
        result
    }

    /// Evaluates the frontier level by level, lowest height first, feeding
    /// in each node a change pushes on the way.
    fn drain_frontier(
        &mut self,
        work: &Work,
        report: &mut SettleReport<V>,
        buffers: &mut Buffers,
        fed: &mut usize,
    ) -> Result<(), Error<N::Error>> {
        let Buffers {
            ready,
            stack,
            levels,
            ..
        } = buffers;
        loop {
            self.feed(levels, fed);
            ready.clear();
            if !levels.pop(ready) {
                // Both queued reruns and newly confirmed readers can start work.
                // Pull just the demanded requests before reconciling waiters.
                ready.extend(self.branch.obligations.pending_starts().filter(|&node| {
                    self.branch.marks[node]
                        && !self.schema.is_eager(node)
                        && self.branch.dependents.of(node).next().is_some()
                }));
                if ready.is_empty() {
                    return Ok(());
                }
                for &node in ready.iter() {
                    self.pull(node, work, report, stack)?;
                }
                continue;
            }
            ready.retain(|node| self.visit(*node));
            // A failed evaluation fails the level before anything of it
            // applies: no pull for an earlier node may retry the read and
            // hide the failure. `Err` is a node blocked on a dirty node.
            let wave = (ready.len() > 1).then(super::wave::Wave::new);
            let outcomes = work.map_ordered(ready, |piece, node| {
                piece.charge(1, ChargedBytes::ZERO)?;
                match self.evaluate(*node, wave.as_ref()) {
                    Ok(outcome) => Ok(Ok(outcome)),
                    Err(Interrupt::Blocked(upstream)) => Ok(Err(upstream)),
                    Err(Interrupt::Failed(error)) => Err(error),
                }
            })?;
            for (node, outcome) in ready.iter().zip(outcomes) {
                // A pull for an earlier node of this level may have settled it.
                if !self.branch.marks[*node] {
                    continue;
                }
                match outcome {
                    Ok(outcome) => self.apply(*node, outcome, report)?,
                    Err(upstream) => {
                        self.raise_height(*node, upstream);
                        self.pull(*node, work, report, stack)?;
                    }
                }
            }
        }
    }

    /// Buckets every frontier entry pushed since `fed` by its height.
    fn feed(&self, levels: &mut Levels, fed: &mut usize) {
        let frontier = &self.branch.frontier;
        for &node in frontier.since(*fed) {
            levels.push(self.height(node), node);
        }
        *fed = frontier.len();
    }

    /// Whether frontier node `node` is a dirty eager node to evaluate. A
    /// dirty lazy node is not evaluated: the first visit pushes its
    /// dirtiness on to its readers, and it stays dirty until read.
    fn visit(&mut self, node: usize) -> bool {
        if !self.branch.marks[node] {
            return false;
        }
        if self.schema.is_eager(node) {
            return true;
        }
        if !self.forwarded(node) {
            self.touch(node);
            self.set_forwarded(node, true);
            self.push_dependents(node);
        }
        false
    }

    /// Clears every dirty eager node no change reached, and every dirty
    /// lazy node above one that no change reached either, evaluating none.
    fn sweep(&mut self, report: &mut SettleReport<V>, stack: &mut Vec<usize>) {
        stack.extend(self.branch.eager_marked.iter().copied());
        while let Some(node) = stack.pop() {
            if !self.branch.marks[node] {
                continue;
            }
            debug_assert!(
                !self.forwarded(node),
                "swept {node}, which a change reached"
            );
            self.touch(node);
            self.branch.marks.set(node, false);
            self.branch.eager_marked.remove(&node);
            report.swept += 1;
            let branch = &self.branch;
            let Some(slot) = branch.slots.get(node) else {
                continue;
            };
            // Every node is reached once when declared, so a swept node has
            // settled before: computed, or held back by its gate (a closed
            // `when`, or a temporal gate that has decided).
            debug_assert!(
                slot.evaluated || slot.held || slot.timing() != TemporalState::default(),
                "swept {node}, which never settled"
            );
            for dep in slot.deps.targets.iter() {
                if let Dep::Node { node: upstream, .. } = dep
                    && branch.marks[*upstream]
                    && !self.forwarded(*upstream)
                {
                    stack.push(*upstream);
                }
            }
        }
    }
}
