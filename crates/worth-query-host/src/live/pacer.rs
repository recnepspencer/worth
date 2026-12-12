//! A live query's pacing, apart from the query it paces: the subscription and
//! authority posture that say something changed, and the worth-signal
//! graph that, for a temporal policy, decides when a change may be re-evaluated. Every observed
//! change bumps the graph's input, a node gated by the policy's combinator
//! passes it on, and an async node, demanded by the node serving its
//! result, turns each pass into one evaluation obligation.

use std::sync::Arc;

use worth_exec::{CancellationSource, ExecutionBudget, Work};
use worth_id::{BranchId, CommitSeq, RecoveryEpoch, Stamp};
use worth_relational::{tick_of, Reader};
use worth_signal::{AsyncNode, AsyncPolicy, Batch, Command, Completion, Condition, FreshNode};
use worth_signal::{Graph, NodeId, Serving, Temporal, Tick};

use super::cursor::LiveCursor;
use crate::home::{Core, DisclosureFingerprint};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// What moved for a live query since its last poll.
pub(super) struct Moves {
    /// Something the principal observes changed.
    pub(super) observed: bool,
    /// The principal's posture moved in a way it observes.
    pub(super) posture: bool,
    /// The posture it moved to through nothing it observes alone.
    pub(super) adopted: Option<DisclosureFingerprint>,
}

/// When and why one live query re-evaluates.
pub(super) struct Pacer {
    cursor: LiveCursor,
    temporal: Option<Box<Schedule>>,
    evaluations: u64,
}

/// Immediate queries have no gate, pending clock or asynchronous work.
/// Only a debounce or throttle needs the signal graph.
struct Schedule {
    graph: Graph<u64, u64>,
    changes: NodeId,
    evaluation: NodeId,
    bumps: u64,
    seq: u64,
}

impl Pacer {
    /// The pacing of a live query following `cursor` under `temporal`.
    pub(super) fn open(cursor: LiveCursor, temporal: Option<Temporal>) -> Result<Self, Error> {
        Ok(Self {
            cursor,
            temporal: temporal.map(Schedule::new).transpose()?.map(Box::new),
            evaluations: 0,
        })
    }

    /// The home, branch and reader the live query evaluates for.
    pub(super) fn audience(&self) -> (Arc<Core>, BranchId, Reader) {
        let cursor = &self.cursor;
        (cursor.core().clone(), cursor.branch(), cursor.reader())
    }

    /// The cursor the live query follows its branch through.
    pub(super) fn cursor(&self) -> &LiveCursor {
        &self.cursor
    }

    pub(super) fn cursor_mut(&mut self) -> &mut LiveCursor {
        &mut self.cursor
    }

    /// Whether what the principal observes changed since the last call (a
    /// commit it may see, a lag, or its session's move to another branch),
    /// and whether its posture moved: a move of its authority arrives as a
    /// lag, and a move to another branch is one to the authority there;
    /// either way the live query evaluates under the authority now,
    /// whatever its pace holds back. A move through nothing it observes
    /// (a hidden relation edit) is neither: it evaluates nothing and counts
    /// nothing, and is answered as the posture it moved to, so the rows
    /// kept under the posture before it stand under that one.
    pub(super) fn moved(&mut self) -> Result<Moves, Error> {
        self.cursor.core().admit(FrontDoorOp::Live)?;
        let moved = self.cursor.poll()?;
        let posture = moved.lagged > 0 || moved.left.is_some();
        Ok(Moves {
            observed: moved.any(),
            posture,
            adopted: moved.readopted.filter(|_| !posture),
        })
    }

    /// Commits the clock (and a change, when `moved`) to the graph, then
    /// discharges every evaluation obligation it starts with `evaluate`.
    pub(super) fn step(
        &mut self,
        moved: bool,
        evaluate: &mut dyn FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        match &mut self.temporal {
            Some(schedule) => schedule.step(&self.cursor, moved, &mut self.evaluations, evaluate),
            None if moved => self.counted(evaluate),
            None => Ok(()),
        }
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
        Ok(tick_of(self.cursor.core().now()?))
    }

    /// When a held change is due to be let through.
    pub(super) fn next_wake(&self) -> Option<Tick> {
        self.temporal.as_ref().and_then(|s| s.graph.next_wake())
    }

    /// Releases the subscription; every later call refuses.
    pub(super) fn close(&mut self) {
        self.cursor.close();
    }
}

impl Schedule {
    fn new(temporal: Temporal) -> Result<Self, Error> {
        let mut graph: Graph<u64, u64> = Graph::new();
        let changes = graph.add_input(0).map_err(signal)?;
        let gate = FreshNode::new(move |reads| Ok(*reads.get(changes)?));
        let gate = gate.gated(Condition::Temporal(temporal));
        let passed = graph.add(gate).map_err(signal)?;
        let evaluation = AsyncNode::new(AsyncPolicy::once(), move |reads| Ok(*reads.get(passed)?));
        let evaluation = graph.add(evaluation).map_err(signal)?;
        let served = FreshNode::new(move |reads| match reads.serving(evaluation)? {
            Serving::Ready(version) | Serving::StaleWhileRevalidating(version) => Ok(*version),
            Serving::Loading | Serving::Failed => Ok(0),
        });
        graph.add(served).map_err(signal)?;
        Ok(Self {
            graph,
            changes,
            evaluation,
            bumps: 0,
            seq: 0,
        })
    }

    fn step(
        &mut self,
        cursor: &LiveCursor,
        moved: bool,
        evaluations: &mut u64,
        evaluate: &mut dyn FnMut() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let budget = ExecutionBudget::new(None, None);
        let work = Work::new(
            cursor.core().config.workers,
            budget,
            CancellationSource::new().token(),
        );
        let mut batch = Batch::new();
        if moved {
            self.bumps += 1;
            batch.set(self.changes, self.bumps);
        }
        batch.advance_clock(tick_of(cursor.core().now()?));
        self.commit(batch)?;
        let settled = self.graph.settle_eager(&work).map_err(signal)?;
        for command in settled.commands().to_vec() {
            let Command::Start { attempt, .. } = command else {
                continue;
            };
            *evaluations += 1;
            let result = evaluate();
            let mut done = Batch::new();
            let completion = match &result {
                Ok(()) => Completion::Succeeded(self.bumps),
                Err(_) => Completion::Failed,
            };
            done.complete(self.evaluation, attempt, completion);
            self.commit(done)?;
            self.graph.settle_eager(&work).map_err(signal)?;
            result?;
        }
        Ok(())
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
