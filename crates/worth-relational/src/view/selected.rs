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

use std::ops::Deref;
use std::sync::{Arc, PoisonError, RwLock};

use crate::derived::DerivedState;
use crate::git::CommitNode;
use crate::Error;

#[derive(Clone)]
pub(crate) struct Selected {
    commit: Arc<CommitNode>,
    pub(super) rank_lookups: Arc<std::sync::atomic::AtomicU64>,
    graph: Arc<RwLock<Option<Arc<DerivedState>>>>,
}

/// A graph as one read opened it, and whether it loaded every input.
pub(super) struct Opened {
    pub(super) state: DerivedState,
    pub(super) whole: bool,
}

impl Selected {
    pub(super) fn new(commit: Arc<CommitNode>) -> Self {
        Self {
            commit,
            graph: Arc::default(),
            rank_lookups: Arc::default(),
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
        if let Some(state) = self
            .graph
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            return Ok(state.clone());
        }
        let mut slot = self.graph.write().unwrap_or_else(PoisonError::into_inner);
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

impl super::ReadView {
    /// Rank lookups while opening this selection's private causal graph.
    /// For operators only, including work on undisclosed rows.
    pub fn causal_rank_lookups(&self) -> u64 {
        self.selected
            .rank_lookups
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}
