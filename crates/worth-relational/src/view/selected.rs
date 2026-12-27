//! The commit a view reads, with the derived graph opened over it. Causal
//! reads of one pin differ only in what they ask of that graph, and opening
//! it costs its whole size, so a view and the answers it shares its pin
//! with open it once.
//!
//! The graph holds what the commit derived, before any disclosure: each
//! read still decides every cell it answers under its own reader's rights.
//! It is never shared further than one reader's pin, and leaves with it. A
//! view of another commit starts with none, since only a new selection can
//! name another commit.

use std::num::NonZeroU64;
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ExecutionBudget, ExecutionRequestPolicy,
};
use worth_id::{CommitSeq, Stamp};

use super::ReadView;
use crate::derived::{signal, DerivedState};
use crate::git::CommitNode;
use crate::Error;

#[derive(Clone)]
pub(crate) struct Selected {
    commit: Arc<CommitNode>,
    graph: Arc<Mutex<Option<Arc<DerivedState>>>>,
}

/// A graph as one read opened it, and whether it loaded every input.
pub(super) struct Opened {
    state: DerivedState,
    whole: bool,
}

impl Selected {
    pub(super) fn new(commit: Arc<CommitNode>) -> Self {
        Self {
            commit,
            graph: Arc::default(),
        }
    }

    pub(super) fn commit(&self) -> &Arc<CommitNode> {
        &self.commit
    }

    /// The commit's graph, opened by the first read to ask. Concurrent
    /// readers wait for that one opening instead of each paying for their
    /// own. A refusal is not kept, nor is a graph that is not whole: the
    /// next read tries again what this one could not load.
    pub(super) fn graph(
        &self,
        open: impl FnOnce() -> Result<Opened, Error>,
    ) -> Result<Arc<DerivedState>, Error> {
        // The slot is only ever filled whole, so a poisoned one still reads.
        let mut slot = self.graph.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = slot.as_ref() {
            return Ok(state.clone());
        }
        let Opened { state, whole } = open()?;
        let state = Arc::new(state);
        if whole {
            *slot = Some(state.clone());
        }
        Ok(state)
    }
}

impl Deref for Selected {
    type Target = CommitNode;

    fn deref(&self) -> &CommitNode {
        &self.commit
    }
}

impl ReadView {
    /// A retained snapshot has its own graph. On a cold head use the
    /// checkpoint's parts. History or replay can leave unsettled nodes;
    /// settle those on a private fork, never publishing a change.
    /// Gates placed under other classes than the program's are rebuilt
    /// first, and the graph with them, as a commit would rebuild them.
    ///
    /// The graph is whole unless an input could not be read. A producer
    /// that ran without one recorded only the inputs before it, so its
    /// graph answers no read after this one.
    pub(super) fn open_graph(&self) -> Result<Opened, Error> {
        let gated = crate::naming::gated(&self.schema, self.rows())?;
        let rows = gated.as_ref().unwrap_or(self.rows());
        let mut state = match (&self.selected.snapshot.derived, &gated) {
            (_, Some(rows)) => DerivedState::rebuilt(&self.schema, rows)?,
            (Some(state), None) => state.clone(),
            (None, None) => {
                self.root
                    .derived
                    .state_at(&self.schema, self.branch, self.commit(), rows)?
            }
        };
        let mut whole = !state.has_deferred();
        if state.graph.has_marked() {
            // At most one frontier evaluation, one completed pull and
            // one blocking push per live node in eager settlement; staged
            // waves settle at least one node per pass across up to n passes.
            // Keyed children join the walk as it goes, so nothing counts it.
            let n = worth_id::usize_to_u64(state.graph.len());
            let keyed = (self.schema.derived().iter()).any(|decl| decl.has_children());
            let units = if keyed {
                None
            } else if self.schema.staged_indexes() {
                n.checked_mul(n.saturating_add(1))
                    .map(|v| (v / 2).max(n.saturating_mul(3)))
            } else {
                n.checked_mul(3)
            };
            // A walk too large to count is bounded by nothing but itself.
            let budget = units
                .and_then(NonZeroU64::new)
                .map_or(unbounded_budget(), |units| {
                    ExecutionBudget::bounded(units, NonZeroU64::MAX)
                });
            let work = issue_root_work(
                ExecutionRequestPolicy::Serial,
                budget,
                uncancellable_token(),
            );
            if self.schema.staged_indexes() {
                while state.graph.has_marked() {
                    let settled = state.settle_view_stage(
                        &self.schema,
                        (rows, &self.selected.snapshot.indexes),
                        &work,
                    )?;
                    // The rows stand, so only the nodes of children are new.
                    let last = state.graph.revision();
                    let next = CommitSeq::new(last.seq().get().saturating_add(1));
                    let stamp = Stamp::new(last.epoch(), next);
                    state.reconcile_children(&self.schema, rows, &settled, &mut None, stamp)?;
                }
            } else {
                state.graph.settle_eager(&work).map_err(signal)?;
            }
            whole = !state.has_deferred() && state.all_settled()?;
        }
        Ok(Opened { state, whole })
    }
}
