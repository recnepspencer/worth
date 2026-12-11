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

use crate::commit::{resplice, DbRoot, LogPosition, Staged};
use crate::Error;

struct Waiting {
    staged: Arc<Staged>,
    at: LogPosition,
    /// Synced, or never asked to be.
    ready: bool,
    /// Writes home rows or changes the branch set: shown only after every
    /// earlier such delta.
    ordered: bool,
}

/// Appended deltas readers cannot see yet, by LSN.
#[derive(Default)]
pub(crate) struct Shown {
    waiting: BTreeMap<u64, Waiting>,
}

/// How one appended delta may be shown.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Showing {
    /// Its sync completed, or it asked for none.
    pub(crate) ready: bool,
    /// It writes home rows or changes the branch set.
    pub(crate) ordered: bool,
}

impl Shown {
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
    pub(crate) fn admit(
        &mut self,
        (published, newest): (&Arc<DbRoot>, &Arc<DbRoot>),
        staged: Arc<Staged>,
        at: LogPosition,
        showing: Showing,
    ) -> Result<Option<Arc<DbRoot>>, Error> {
        if self.waiting.is_empty() && showing.ready {
            return Ok(Some(newest.clone()));
        }
        self.waiting.insert(
            at.lsn,
            Waiting {
                staged,
                at,
                ready: showing.ready,
                ordered: showing.ordered,
            },
        );
        self.drain(published, newest)
    }

    /// Marks every delta through `through` synced and shows what may be.
    pub(crate) fn synced(
        &mut self,
        through: u64,
        (published, newest): (&Arc<DbRoot>, &Arc<DbRoot>),
    ) -> Result<Option<Arc<DbRoot>>, Error> {
        for (_, waiting) in self.waiting.range_mut(..=through) {
            waiting.ready = true;
        }
        self.drain(published, newest)
    }

    /// Shows every ready delta no earlier ordered delta holds back, onto a
    /// copy of `published`; once none waits, readers see `newest`.
    fn drain(
        &mut self,
        published: &Arc<DbRoot>,
        newest: &Arc<DbRoot>,
    ) -> Result<Option<Arc<DbRoot>>, Error> {
        let mut shown: Vec<u64> = Vec::new();
        let mut blocked = false;
        for (lsn, waiting) in &self.waiting {
            match (waiting.ready, waiting.ordered) {
                (true, true) if !blocked => shown.push(*lsn),
                (true, false) => shown.push(*lsn),
                (false, true) => blocked = true,
                (true, true) | (false, false) => {}
            }
        }
        if shown.is_empty() {
            return Ok(None);
        }
        if shown.len() == self.waiting.len() {
            self.waiting.clear();
            return Ok(Some(newest.clone()));
        }
        let mut next = (**published).clone();
        for lsn in shown {
            if let Some(waiting) = self.waiting.remove(&lsn) {
                resplice(&mut next, &waiting.staged, waiting.at)?;
            }
        }
        Ok(Some(Arc::new(next)))
    }
}
