//! One settlement as an operator's counters see it. It decides nothing: with
//! no counter sampled it keeps nothing.
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use worth_id::EntityId;
use worth_signal::{NodeId, SettleReport};

use super::state::GraphReads;
use super::wave::WaveWork;
use super::{DerivedState, Target};
use crate::schema::{AttemptScope, AttemptStats, Fault, Produced, ProducerFailure, Schema};

pub(crate) struct Attempt {
    pub(crate) work: Option<Box<super::CommitWork>>,
    scope: AttemptScope,
    schema: Schema,
    /// The declaration and subject of every callback it completed.
    completed: Vec<(u32, EntityId)>,
}

/// The nodes of a wave whose latest run met a stop.
pub(crate) struct Halted(Option<Mutex<BTreeSet<NodeId>>>);

impl Halted {
    pub(crate) fn note(&self, node: NodeId, reads: &GraphReads<'_>) {
        if let Some(halted) = &self.0 {
            let mut halted = halted.lock().unwrap_or_else(PoisonError::into_inner);
            // A run ahead of its turn may stop, and then complete in turn.
            match reads.work().first_stop() {
                Some(_) => halted.insert(node),
                None => halted.remove(&node),
            };
        }
    }
}

impl Attempt {
    pub(crate) fn new(scope: AttemptScope, schema: &Schema) -> Self {
        Self {
            scope,
            schema: schema.clone(),
            work: schema.observing_work().then(Box::default),
            completed: Vec::new(),
        }
    }

    /// Whether what it settles lands in a commit of its own. No other
    /// attempt may move a counter of what commits did.
    pub(crate) fn canonical(&self) -> bool {
        self.scope == AttemptScope::Canonical
    }

    /// Its answers were sealed, or kept for a later attempt.
    pub(crate) fn keep(mut self) {
        self.completed.clear();
    }

    pub(crate) fn halted(&self) -> Halted {
        let tracing = self.schema.tracing_settlement();
        Halted(tracing.then(Mutex::default))
    }

    /// Counts the first of `nodes` that a stop ended.
    pub(crate) fn stopped(&self, state: &DerivedState, nodes: &[NodeId], halted: Halted) {
        let Halted(Some(halted)) = halted else { return };
        let halted = halted.into_inner().unwrap_or_else(PoisonError::into_inner);
        let first = nodes.iter().find(|node| halted.contains(node));
        self.count(state, first, |s| s.stopped += 1);
    }

    pub(crate) fn rerun<'n>(&self, state: &DerivedState, nodes: impl Iterator<Item = &'n NodeId>) {
        self.count(state, nodes, |s| s.retries += 1);
    }

    pub(crate) fn settled(
        &mut self,
        state: &DerivedState,
        settled: &SettleReport<Produced>,
        records: &[(NodeId, WaveWork)],
    ) {
        let tracing = self.schema.tracing_settlement();
        if !tracing && self.work.is_none() {
            return;
        }
        for (node, work) in records {
            let Some(target) = state.target_of(*node) else {
                continue;
            };
            let Some(probes) = &work.probes else {
                self.add(target, |s| s.replays += 1);
                continue;
            };
            if let Some(summary) = &mut self.work
                && summary.evaluation(state, *node, target, probes).is_none()
            {
                // A missing trace must never yield a partial report with zero scans.
                self.work = None;
            }
            if !tracing {
                continue;
            }
            let declined = matches!(
                state.graph.peek(*node),
                Ok(Some(Err(ProducerFailure {
                    fault: Fault::Refused(_),
                    ..
                })))
            );
            self.add(target, |s| {
                s.executions += 1;
                s.declined += u64::from(declined);
            });
            self.completed.push((target.0, target.1));
            if self.canonical() {
                self.schema.count((target.0, target.1), |s| {
                    s.probe_candidates += probes.candidates;
                    s.probe_hits += probes.hits;
                });
            }
        }
        self.count(state, settled.cut_off_nodes(), |s| s.equal_outputs += 1);
        self.rerun(state, settled.waits().iter().map(|(node, _)| node));
    }

    fn count<'n>(
        &self,
        state: &DerivedState,
        nodes: impl IntoIterator<Item = &'n NodeId>,
        event: impl Fn(&mut AttemptStats),
    ) {
        if self.schema.tracing_settlement() {
            for target in nodes.into_iter().filter_map(|node| state.target_of(*node)) {
                self.add(target, &event);
            }
        }
    }

    fn add(&self, target: Target, event: impl Fn(&mut AttemptStats)) {
        self.schema
            .count_attempt(self.scope, (target.0, target.1), event);
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        for target in self.completed.drain(..) {
            self.schema
                .count_attempt(self.scope, target, |s| s.discarded += 1);
        }
    }
}
