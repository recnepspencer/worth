//! The commit log: the session branch's first-parent history, newest
//! first, as the principal may observe it, one bounded page at a time.
//! A principal who may not read the branch sees an empty log, and a
//! cursor outside the branch's history ends the log, so neither tells an
//! unreadable history from an absent one.

use worth_authz::Ability;
use worth_id::{BranchId, CommitId, EntityId};

use super::Session;
use crate::home::Core;
use crate::journal::{self, CommitRecord};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// Bounds the commits one page walks past without a journal entry.
const UNJOURNALED_PER_PAGE: usize = 256;

/// One page of a commit log.
#[derive(Clone, Debug)]
pub struct CommitLogPage {
    records: Vec<CommitRecord>,
    next: Option<CommitId>,
}

impl CommitLogPage {
    /// The page's commits, newest first, each as the principal observes it.
    pub fn records(&self) -> &[CommitRecord] {
        &self.records
    }

    /// The cursor of the next page; `None` once the log is exhausted.
    pub fn next(&self) -> Option<CommitId> {
        self.next
    }
}

impl<P> Session<P> {
    /// Up to `limit` landed commits of the session branch's first-parent
    /// history, newest first, older than `after` when it is given (the
    /// cursor a previous page returned).
    pub fn commit_log(
        &self,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<CommitLogPage, Error> {
        self.core.admit(FrontDoorOp::CommitLog)?;
        log(&self.core, (self.branch()?, self.principal()), after, limit)
    }
}

/// The commit log page of `branch` as `principal` may observe it.
fn log(
    core: &Core,
    (branch, principal): (BranchId, EntityId),
    after: Option<CommitId>,
    limit: usize,
) -> Result<CommitLogPage, Error> {
    let empty = CommitLogPage {
        records: Vec::new(),
        next: None,
    };
    let head = core.fenced_read(branch, principal, None)?.view;
    // The log describes every commit, hidden rows' included: reading it is
    // a branch-wide read granted on the branch, beyond entering it.
    if !(head.allows_on_branch(Ability::Enter)? && head.allows_on_branch(Ability::Read)?) {
        return Ok(empty);
    }
    let parent_of = |commit: CommitId| match core.fenced_read(branch, principal, Some(commit)) {
        Ok(fenced) => Ok(fenced.view.commit_facts().parents.first().copied()),
        Err(Error::Relational(refused))
            if matches!(*refused, worth_relational::Error::UnknownCommit(_)) =>
        {
            Ok(None)
        }
        Err(other) => Err(other),
    };
    let mut cursor = match after {
        None => Some(head.commit()),
        Some(after) => parent_of(after)?,
    };
    let (mut records, mut skipped, mut scanned) = (Vec::new(), 0, None);
    while let Some(commit) = cursor {
        if records.len() == limit || skipped == UNJOURNALED_PER_PAGE {
            break;
        }
        match journal::read(core, branch, principal, commit)? {
            Some(record) => records.push(record),
            None => skipped += 1,
        }
        scanned = Some(commit);
        cursor = parent_of(commit)?;
    }
    // The cursor is the last commit scanned, journaled or not, so a page
    // that met only unjournaled commits still moves the next one on.
    let next = cursor.and(scanned);
    Ok(CommitLogPage { records, next })
}
