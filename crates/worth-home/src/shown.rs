//! Readers see durable changes once synced and independent memory-only changes at append.
//! Home rows and branch membership always advance in WAL order. Lanes stay held through
//! visibility, so a successor can only stage against visible branch state.

use std::{collections::BTreeMap, sync::Arc};
use worth_id::BranchId;

/// What one shown delta may have moved.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PostureChange {
    /// The log position of the delta.
    pub lsn: u64,
    /// Whether it changed authorization rows or a branch's protection, so
    /// any principal's posture may have moved.
    pub authority: bool,
    /// New branch postures and branches whose relation epoch moved under
    /// a policy that discloses through relations, ascending.
    pub branches: Vec<BranchId>,
}

use crate::{Error, WorkLaneMask};
use worth_relational::{resplice, DbRoot, LogPosition, Staged};

struct Waiting {
    staged: Arc<Staged>,
    at: LogPosition,
    showing: Showing,
}

/// The root about to become visible and each authority transition on
/// the way there. A batched sync must not hide a revoke followed by a
/// regrant, or decide a relation edit through an as-yet unshown grant.
pub(super) struct Publication {
    pub root: Arc<DbRoot>,
    pub transitions: Vec<Transition>,
    pub lanes: WorkLaneMask,
}

pub(super) struct Transition {
    pub reconcile: bool,
    pub change: Option<PostureChange>,
    pub staged: Arc<Staged>,
    pub before: Arc<DbRoot>,
    pub after: Arc<DbRoot>,
}
impl Publication {
    fn at(root: &Arc<DbRoot>) -> Self {
        Self {
            root: root.clone(),
            transitions: Vec::new(),
            lanes: WorkLaneMask::default(),
        }
    }
    fn advance(&mut self, waiting: Waiting, newest: Option<&Arc<DbRoot>>) -> Result<(), Error> {
        self.lanes = self.lanes.union(WorkLaneMask::of(&waiting.staged));
        let before = (waiting.staged.branch.is_some()
            || waiting.staged.moves_branch_set()
            || waiting.showing.reconcile
            || waiting.showing.posture.is_some()
            || moves_rows(&waiting.staged))
        .then(|| self.root.clone());
        if let Some(root) = newest {
            self.root = root.clone();
        } else {
            resplice(Arc::make_mut(&mut self.root), &waiting.staged, waiting.at)?;
        }
        if let Some(before) = before {
            self.transitions.push(Transition {
                reconcile: waiting.showing.reconcile,
                change: waiting.showing.posture,
                staged: waiting.staged,
                before,
                after: self.root.clone(),
            });
        }
        Ok(())
    }
}

/// Whether a live subscriber may be told of the delta.
fn moves_rows(staged: &Staged) -> bool {
    !staged.changes.is_empty() || staged.home_records().next().is_some()
}

/// Appended deltas readers cannot see yet, by LSN.
#[derive(Default)]
pub(crate) struct Shown {
    // A memory-only delta may become visible before an earlier sync.
    // Release diagnostics only through the first gap in the log.
    events: std::collections::VecDeque<crate::TransactionEvent>,
    waiting: BTreeMap<u64, Waiting>,
    covered: u64,
}

/// How one appended delta may be shown.
pub(super) struct Showing {
    pub(super) event: Option<crate::TransactionEvent>,
    pub(super) reconcile: bool,
    pub(super) posture: Option<PostureChange>,
    /// Only a confirmed Store floor can satisfy a strict delta.
    pub(super) need: Need,
    /// It writes home rows or changes the branch set.
    pub(super) ordered: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Need {
    Assigned,
    Covered,
}
impl Shown {
    pub(super) fn installed_events(
        &mut self,
    ) -> impl Iterator<Item = crate::TransactionEvent> + '_ {
        let end = self.contiguous_end(u64::MAX);
        std::iter::from_fn(move || self.events.pop_front_if(|event| event.lsn <= end))
    }

    /// Highest unresolved position in the writer snapshot. A visible
    /// sparse append cannot stand in for a missing predecessor.
    pub(super) fn pending_through(&self) -> Option<u64> {
        self.waiting.keys().next_back().copied()
    }
    pub(super) fn contiguous_end(&self, last: u64) -> u64 {
        self.waiting
            .first_key_value()
            .map_or(last, |(&first, _)| first.saturating_sub(1))
    }
    pub(super) fn shows_prefix(&self, through: u64) -> bool {
        self.waiting.range(..=through).next().is_none()
    }
    fn ready(&self, waiting: &Waiting) -> bool {
        waiting.showing.need == Need::Assigned || waiting.at.lsn <= self.covered
    }
    /// Whether the delta at `lsn` is shown.
    pub(super) fn shows(&self, lsn: u64) -> bool {
        !self.waiting.contains_key(&lsn)
    }
    /// Together with the published root, these deltas cover the writer's
    /// cut even while durability acknowledgements are outstanding.
    pub(super) fn pending(&self) -> impl Iterator<Item = &Arc<Staged>> {
        self.waiting.values().map(|waiting| &waiting.staged)
    }
    /// Deltas appended but not shown.
    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }
    /// Whether readers see the writer's root itself.
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
    /// Admits the delta just spliced onto `newest` at `at`, showing what
    /// may be shown. Answers the root readers see next, if it changed.
    pub(super) fn admit(
        &mut self,
        (published, newest): (&Arc<DbRoot>, &Arc<DbRoot>),
        staged: Arc<Staged>,
        at: LogPosition,
        mut showing: Showing,
    ) -> Result<Option<Publication>, Error> {
        self.events.extend(showing.event.take());
        let waiting = Waiting {
            staged,
            at,
            showing,
        };
        if self.waiting.is_empty() && self.ready(&waiting) {
            let mut next = Publication::at(published);
            next.advance(waiting, Some(newest))?;
            return Ok(Some(next));
        }
        let ready = self.ready(&waiting);
        self.waiting.insert(at.lsn, waiting);
        if !ready {
            return Ok(None);
        }
        self.drain(published, newest)
    }
    /// Marks every delta through `through` synced and shows what may be.
    pub(super) fn synced(
        &mut self,
        through: u64,
        (published, newest): (&Arc<DbRoot>, &Arc<DbRoot>),
    ) -> Result<Option<Publication>, Error> {
        self.covered = self.covered.max(through);
        self.drain(published, newest)
    }
    /// Shows every ready delta no earlier ordered delta holds back, onto a
    /// copy of `published`; once none waits, readers see `newest`.
    fn drain(
        &mut self,
        published: &Arc<DbRoot>,
        newest: &Arc<DbRoot>,
    ) -> Result<Option<Publication>, Error> {
        let mut shown: Vec<u64> = Vec::new();
        let mut blocked = false;
        for (lsn, waiting) in &self.waiting {
            match (self.ready(waiting), waiting.showing.ordered) {
                (true, true) if !blocked => shown.push(*lsn),
                (true, false) => shown.push(*lsn),
                (false, true) => blocked = true,
                (true, true) | (false, false) => {}
            }
        }
        if shown.is_empty() {
            return Ok(None);
        }
        let complete = shown.len() == self.waiting.len();
        if complete
            && self.waiting.values().all(|w| {
                !w.showing.reconcile
                    && w.showing.posture.is_none()
                    && w.staged.rewind.is_none()
                    && !moves_rows(&w.staged)
            })
        {
            let mut next = Publication::at(newest);
            for waiting in std::mem::take(&mut self.waiting).values() {
                next.lanes = next.lanes.union(WorkLaneMask::of(&waiting.staged));
            }
            return Ok(Some(next));
        }
        let mut next = Publication::at(published);
        for lsn in shown {
            let waiting = self.waiting.remove(&lsn).ok_or(Error::Poisoned)?;
            next.advance(waiting, self.waiting.is_empty().then_some(newest))?;
        }
        Ok(Some(next))
    }
}
