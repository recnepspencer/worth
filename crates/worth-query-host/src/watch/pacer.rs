//! A watch's pacing, apart from the query it paces: the subscription and
//! authority posture that say something changed, and the worth-signal
//! graph that decides when a change may be re-evaluated. Every observed
//! change bumps the graph's input, a node gated by the policy's combinator
//! passes it on, and an async node, demanded by the node serving its
//! result, turns each pass into one evaluation obligation.

use std::sync::Arc;

use worth_exec::{CancellationSource, ExecutionBudget, Work};
use worth_id::{BranchId, CommitSeq, RecoveryEpoch, Stamp};
use worth_relational::{tick_of, Reader, Subscription};
use worth_signal::{AsyncNode, AsyncPolicy, Batch, Command, Completion, Condition, FreshNode};
use worth_signal::{Graph, NodeId, Serving, Temporal, Tick};

use crate::home::{Core, DisclosureFingerprint};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// When and why one watch re-evaluates.
pub(super) struct Pacer {
    core: Arc<Core>,
    reader: Reader,
    branch: BranchId,
    subscription: Option<Subscription>,
    graph: Graph<u64, u64>,
    changes: NodeId,
    evaluation: NodeId,
    bumps: u64,
    seq: u64,
    posture: DisclosureFingerprint,
    evaluations: u64,
}

impl Pacer {
    /// The pacing of `reader`'s watch on `branch` under `temporal`.
    pub(super) fn open(
        core: &Arc<Core>,
        (branch, reader): (BranchId, Reader),
        temporal: Option<Temporal>,
    ) -> Result<Self, Error> {
        core.entered_read(branch, reader, None)?;
        let mut graph: Graph<u64, u64> = Graph::new();
        let changes = graph.add_input(0).map_err(signal)?;
        let gate = FreshNode::new(move |reads| Ok(*reads.get(changes)?));
        let gate = match temporal {
            Some(temporal) => gate.gated(Condition::Temporal(temporal)),
            None => gate,
        };
        let passed = graph.add(gate).map_err(signal)?;
        let evaluation = AsyncNode::new(AsyncPolicy::once(), move |reads| Ok(*reads.get(passed)?));
        let evaluation = graph.add(evaluation).map_err(signal)?;
        let served = FreshNode::new(move |reads| match reads.serving(evaluation)? {
            Serving::Ready(version) | Serving::StaleWhileRevalidating(version) => Ok(*version),
            Serving::Loading | Serving::Failed => Ok(0),
        });
        graph.add(served).map_err(signal)?;
        Ok(Self {
            subscription: Some(core.rel.subscribe(branch, reader.principal())?),
            posture: core.posture(reader, branch)?,
            core: core.clone(),
            reader,
            branch,
            graph,
            changes,
            evaluation,
            bumps: 0,
            seq: 0,
            evaluations: 0,
        })
    }

    /// The home, branch and reader the watch evaluates for.
    pub(super) fn audience(&self) -> (Arc<Core>, BranchId, Reader) {
        (self.core.clone(), self.branch, self.reader)
    }

    /// Whether what the principal observes changed since the last call (a
    /// commit it may see, a lag, or its authority moving), and whether its
    /// authority moved.
    pub(super) fn moved(&mut self) -> Result<(bool, bool), Error> {
        let Some(subscription) = &self.subscription else {
            return Err(Error::WatchClosed);
        };
        self.core.admit(FrontDoorOp::WatchQuery)?;
        let (commits, lagged) = subscription.poll()?;
        let posture = self.core.posture(self.reader, self.branch)?;
        let posture_moved = posture != self.posture;
        self.posture = posture;
        Ok((
            !commits.is_empty() || lagged > 0 || posture_moved,
            posture_moved,
        ))
    }

    /// Commits the clock (and a change, when `moved`) to the graph, then
    /// discharges every evaluation obligation it starts with `evaluate`.
    pub(super) fn step(
        &mut self,
        moved: bool,
        evaluate: &mut dyn FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let budget = ExecutionBudget::new(None, None);
        let work = Work::new(
            self.core.config.workers,
            budget,
            CancellationSource::new().token(),
        );
        let mut batch = Batch::new();
        if moved {
            self.bumps += 1;
            batch.set(self.changes, self.bumps);
        }
        batch.advance_clock(self.tick()?);
        self.commit(batch)?;
        let settled = self.graph.settle_eager(&work).map_err(signal)?;
        for command in settled.commands().to_vec() {
            let Command::Start { attempt, .. } = command else {
                continue;
            };
            self.counted(evaluate)?;
            let mut done = Batch::new();
            done.complete(self.evaluation, attempt, Completion::Succeeded(self.bumps));
            self.commit(done)?;
            self.graph.settle_eager(&work).map_err(signal)?;
        }
        Ok(())
    }

    /// Runs `evaluate` once, counted.
    pub(super) fn counted(
        &mut self,
        evaluate: &mut dyn FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.evaluations += 1;
        evaluate()
    }

    pub(super) fn evaluations(&self) -> u64 {
        self.evaluations
    }

    /// The pacing's tick now, by the home's clock.
    pub(super) fn tick(&self) -> Result<Tick, Error> {
        Ok(tick_of(self.core.now()?))
    }

    /// When a held change is due to be let through.
    pub(super) fn next_wake(&self) -> Option<Tick> {
        self.graph.next_wake()
    }

    /// Releases the subscription; every later call refuses.
    pub(super) fn close(&mut self) {
        self.subscription = None;
    }

    fn commit(&mut self, batch: Batch<u64, u64>) -> Result<(), Error> {
        self.seq += 1;
        let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(self.seq));
        self.graph.commit(stamp, batch).map_err(signal)?;
        Ok(())
    }
}

fn signal(error: worth_signal::Error) -> Error {
    worth_relational::Error::Signal(error).into()
}
