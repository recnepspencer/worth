//! What readers may see. The writer's root holds every delta the WAL holds;
//! readers see a root holding only those a power loss could not take back
//! from a branch that asked to survive one. A delta that asks for no sync
//! and moves only its own branches is shown the moment it is appended,
//! whatever other branch is still syncing; a delta that waits for its sync
//! is shown once the sync covers it. Deltas that write home rows or change
//! the set of branches are shown in log order among themselves, so the
//! shown home rows and branch set are always a prefix of the log's. Once nothing waits, readers see the writer's root
//! itself.
//!
//! A delta waiting here never blocks one on another branch: every delta
//! holds its branches' lanes until it is shown, so a later delta that
//! reads those branches is not even staged before then.

use std::collections::BTreeMap;
use std::sync::Arc;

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

use crate::Error;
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
    pub rewinds: Vec<(BranchId, u64)>,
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
            rewinds: Vec::new(),
        }
    }

    fn advance(&mut self, waiting: Waiting, newest: Option<&Arc<DbRoot>>) -> Result<(), Error> {
        if let Some(branch) = waiting.staged.rewind {
            self.rewinds.push((branch, waiting.at.lsn));
        }
        let before = (waiting.showing.reconcile
            || waiting.showing.posture.is_some()
            || !waiting.staged.changes.is_empty())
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

/// Appended deltas readers cannot see yet, by LSN.
#[derive(Default)]
pub(crate) struct Shown {
    waiting: BTreeMap<u64, Waiting>,
    covered: u64,
}

/// How one appended delta may be shown.
pub(super) struct Showing {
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
        showing: Showing,
    ) -> Result<Option<Publication>, Error> {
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
                    && w.staged.changes.is_empty()
            })
        {
            self.waiting.clear();
            return Ok(Some(Publication::at(newest)));
        }
        let mut next = Publication::at(published);
        for lsn in shown {
            let waiting = self.waiting.remove(&lsn).ok_or(Error::Poisoned)?;
            next.advance(waiting, self.waiting.is_empty().then_some(newest))?;
        }
        Ok(Some(next))
    }
}
