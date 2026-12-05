//! Which commits' events a commit holds, and what became of them there.
//!
//! An event belongs to the commit that authored it. A merge, a pick and the
//! creation of a branch author none: a merge's events are its ancestors', and a
//! pick's are the ones its patch names. A commit therefore holds the events of
//! every ancestor that authors, and of every pick among its ancestors, each once.
use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::{ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionRequest};

use super::graph_walk;
use super::{CompositeHistoryCatalogState, CompositeMergeBaseDenial, CompositeRuntimeWorldCommit};
use crate::history::{DirectedPatch, PatchDirection};
use worth_runtime_world_history_dag::facade::exclusive_commits;

mod backing;
use backing::map_denial;
pub(super) use backing::OriginSet;

type Denial = CompositeMergeBaseDenial;

/// What became of one origin's events at a head that holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OriginStanding {
    /// Applied more often than undone.
    Active,
    /// Undone as often as applied.
    Compensated,
    /// An application again of several origins, of which some are undone.
    Mixed,
}

/// Commits are named by their owner ordinals, which only grow. Nothing can carry
/// a commit's events before that commit exists.
pub(super) struct EventOrigins<'state, 'request, 'authority> {
    state: &'state CompositeHistoryCatalogState,
    budget: NonZeroUsize,
    execution: ExecutionRequest<'request, 'authority>,
    found: RefCell<ExecutionOrderedMap<(u64, u64), Arc<OriginSet>>>,
    applications: RefCell<ExecutionOrderedMap<(u64, u64), i64>>,
}

impl<'state, 'request, 'authority> EventOrigins<'state, 'request, 'authority> {
    pub(super) fn new(
        state: &'state CompositeHistoryCatalogState,
        execution: ExecutionRequest<'request, 'authority>,
        budget: NonZeroUsize,
    ) -> Self {
        Self {
            state,
            budget,
            execution,
            found: RefCell::default(),
            applications: RefCell::default(),
        }
    }

    /// The origins `head` holds and its ancestor `below` does not.
    ///
    /// Complexity: O(commits of `head` newer than `below`), and for each pick
    /// newer than the oldest of those origins, one ancestry walk.
    pub(super) fn between(&self, head: u64, below: u64) -> Result<Arc<OriginSet>, Denial> {
        if let Some(found) = self.found.borrow().get(&(head, below)) {
            return Ok(found.clone());
        }
        let (range, _backing) = self.exclusive(head, below)?;
        self.among(&range, (head, below))
    }

    /// The same, of a range already walked.
    pub(super) fn among(
        &self,
        range: &[u64],
        (head, below): (u64, u64),
    ) -> Result<Arc<OriginSet>, Denial> {
        let mut known = OriginSet::default();
        known.extend(self.execution, range.iter().copied())?;
        let mut origins = OriginSet::default();
        for ordinal in &known.rows {
            let commit = self.commit(*ordinal)?;
            if commit.authors_events() {
                origins.insert(self.execution, *ordinal)?;
            } else if let Some(patch) = commit.patch() {
                origins.extend(self.execution, self.of_patch(patch)?.rows.iter().copied())?;
            }
        }
        let mut held = OriginSet::default();
        for origin in origins.rows.difference(&known.rows) {
            if self.is_ancestor(*origin, below)? {
                held.insert(self.execution, *origin)?;
            }
        }
        if let Some(oldest) = origins.rows.first() {
            for (ordinal, patch) in self.patching(*oldest, below, PatchDirection::Forward) {
                if !known.rows.contains(&ordinal) && self.is_ancestor(ordinal, below)? {
                    held.extend(self.execution, self.of_patch(patch)?.rows.iter().copied())?;
                }
            }
        }
        origins.rows.retain(|origin| !held.rows.contains(origin));
        let origins = Arc::new(origins);
        self.found
            .borrow_mut()
            .insert_cloned_native_for_request(&(head, below), &origins, self.execution)
            .map_err(map_denial)?;
        Ok(origins)
    }

    /// The origins a patch brings a target that has none of them.
    pub(super) fn of_patch(&self, patch: &DirectedPatch) -> Result<Arc<OriginSet>, Denial> {
        self.between(patch.commit.ordinal(), patch.parent.ordinal())
    }

    /// Whether `head` holds the events `origin` authored.
    pub(super) fn holds(&self, head: u64, origin: u64) -> Result<bool, Denial> {
        if self.is_ancestor(origin, head)? {
            return Ok(true);
        }
        for (ordinal, patch) in self.patching(origin, head, PatchDirection::Forward) {
            if self.is_ancestor(ordinal, head)? && self.of_patch(patch)?.rows.contains(&origin) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What became of `origin` at a `head` that holds it.
    ///
    /// A commit that applied a change again stands as what it applied does:
    /// undoing the change by its first name undid that application too, and
    /// undoing part of the change undid part of it.
    pub(super) fn standing(&self, head: u64, origin: u64) -> Result<OriginStanding, Denial> {
        if self.applied(head, origin)? <= 0 {
            return Ok(OriginStanding::Compensated);
        }
        let mut standing = None;
        match self.commit(origin)?.patch() {
            Some(patch) if patch.direction == PatchDirection::Reapply => {
                for &reapplied in &self.of_patch(patch)?.rows {
                    let next = self.standing(head, reapplied)?;
                    let beside = standing.unwrap_or(next);
                    standing = Some(if beside == next {
                        next
                    } else {
                        OriginStanding::Mixed
                    });
                }
            }
            _ => {}
        }
        Ok(standing.unwrap_or(OriginStanding::Active))
    }

    /// How often `head` applies the change `origin` authored: once where it holds
    /// `origin`, once more for each application again of it, and once less for each
    /// revert of it, each as often as it is itself applied. A pick and what it was
    /// picked from are one origin, so no name of a change counts apart.
    ///
    /// Every term is of a later commit, so this ends.
    fn applied(&self, head: u64, origin: u64) -> Result<i64, Denial> {
        if let Some(applied) = self.applications.borrow().get(&(head, origin)) {
            return Ok(*applied);
        }
        let mut applied = i64::from(self.holds(head, origin)?);
        for (direction, sign) in [
            (PatchDirection::Reapply, 1),
            (PatchDirection::Compensate, -1),
        ] {
            for (user, patch) in self.patching(origin, head, direction) {
                if self.of_patch(patch)?.rows.contains(&origin) {
                    let again = self.applied(head, user)?.saturating_mul(sign);
                    applied = applied.saturating_add(again);
                }
            }
        }
        self.applications
            .borrow_mut()
            .insert_cloned_native_for_request(&(head, origin), &applied, self.execution)
            .map_err(map_denial)?;
        Ok(applied)
    }

    /// The installed commits after `oldest`, and no newer than `newest`, that use
    /// a patch this way.
    fn patching(
        &self,
        oldest: u64,
        newest: u64,
        direction: PatchDirection,
    ) -> impl Iterator<Item = (u64, &DirectedPatch)> {
        let after = (
            std::ops::Bound::Excluded(oldest),
            std::ops::Bound::Included(newest),
        );
        let newer = (oldest < newest).then(|| self.state.patching.range(after));
        newer.into_iter().flatten().filter_map(move |ordinal| {
            let patch = self.commit(*ordinal).ok()?.patch()?;
            (patch.direction == direction).then_some((*ordinal, patch))
        })
    }

    fn is_ancestor(&self, commit: u64, head: u64) -> Result<bool, Denial> {
        if commit == head {
            return Ok(true);
        }
        if commit > head {
            return Ok(false);
        }
        if let Some((contains, _)) = super::merge_reach::contains(
            &self.execution,
            self.state,
            commit,
            head,
            self.budget.get(),
        )? {
            return Ok(contains);
        }
        Ok(self.exclusive(commit, head)?.0.is_empty())
    }

    fn exclusive(
        &self,
        head: u64,
        below: u64,
    ) -> Result<(Vec<u64>, Option<ExecutionMemoryReservation>), Denial> {
        let (walked, backing) = graph_walk::read_backed(&self.execution, self.state, |view| {
            exclusive_commits(view, head, below, self.budget.get())
        })?;
        Ok((walked.commits, backing))
    }

    fn commit(&self, ordinal: u64) -> Result<&CompositeRuntimeWorldCommit, Denial> {
        self.state
            .by_ordinal
            .get(&ordinal)
            .and_then(|identity| self.state.entries.get(identity)?.get())
            .map(|entry| entry.commit())
            .ok_or(Denial::HistoryUnavailable)
    }
}
