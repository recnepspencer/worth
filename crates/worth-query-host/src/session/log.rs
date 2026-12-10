//! The commit log: the session branch's first-parent history, newest
//! first, as the principal may observe it, one bounded page at a time,
//! each page walked inside one view of one root. Each commit's account
//! (actor, time and summary) is the commit's own, recorded in it by the
//! front door. A principal who may not read the branch sees an empty log,
//! and a cursor outside the branch's history ends the log, so neither
//! tells an unreadable history from an absent one.

use worth_authz::DisclosedField;
use worth_authz::GateId;
use worth_id::CommitId;
use worth_relational::{CommitKind, DisclosedCommit};
use worth_value::Timestamp;

use super::Session;
use crate::diagnostics::TransactionKind;
use crate::home::Fenced;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// Bounds the commits one page walks past without an account.
const UNACCOUNTED_PER_PAGE: usize = 256;

/// One commit the front door landed, as its reader may observe it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord {
    commit: CommitId,
    kind: TransactionKind,
    parents: Vec<CommitId>,
    at: Timestamp,
    actor: DisclosedField,
    summary: String,
    approvers: Vec<DisclosedField>,
    bypassed: Vec<GateId>,
}

impl CommitRecord {
    fn of(account: DisclosedCommit) -> Self {
        Self {
            commit: account.commit,
            kind: kind_of(account.kind),
            parents: account.parents,
            at: account.at,
            actor: account.actor,
            summary: account.summary,
            approvers: account.approvers,
            bypassed: account.bypassed,
        }
    }

    pub fn commit(&self) -> CommitId {
        self.commit
    }

    pub fn kind(&self) -> TransactionKind {
        self.kind
    }

    /// The commit's parents: the branch head it was made on first, a
    /// merged source second.
    pub fn parents(&self) -> &[CommitId] {
        &self.parents
    }

    pub fn timestamp(&self) -> Timestamp {
        self.at
    }

    /// The committing principal, withheld from a reader without
    /// `ReadSensitive` on the branch.
    pub fn actor(&self) -> &DisclosedField {
        &self.actor
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// The approvers whose recorded approvals a merge counted, each
    /// withheld as the actor is.
    pub fn approvers(&self) -> &[DisclosedField] {
        &self.approvers
    }

    /// The gates and approval rules the committing principal bypassed.
    pub fn bypassed(&self) -> &[GateId] {
        &self.bypassed
    }
}

/// The front-door movement a commit of `kind` records: a commit is a
/// batch unless the spine made it as a merge, replay, adoption or
/// transition. Undo, redo and checkout move a branch without a commit.
fn kind_of(kind: CommitKind) -> TransactionKind {
    match kind {
        CommitKind::Merge => TransactionKind::Merge,
        CommitKind::CherryPick => TransactionKind::CherryPick,
        CommitKind::Revert => TransactionKind::Revert,
        CommitKind::GestureAdopt => TransactionKind::GestureAdopt,
        CommitKind::ProgramTransition => TransactionKind::ProgramTransition,
        CommitKind::Root | CommitKind::User | CommitKind::Reconcile => TransactionKind::Action,
    }
}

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
        let Some(Fenced { view, .. }) =
            (self.core).try_open_view(self.branch()?, self.reader(), None)?
        else {
            return Ok(CommitLogPage {
                records: Vec::new(),
                next: None,
            });
        };
        let log = view.commit_log(after, limit, UNACCOUNTED_PER_PAGE)?;
        Ok(CommitLogPage {
            records: log.commits.into_iter().map(CommitRecord::of).collect(),
            next: log.next,
        })
    }

    /// The account of `commit` on the session's branch as the principal
    /// may observe it: `None` when the commit is not in the branch's
    /// history, the principal may not read the branch, or the front door
    /// did not land it.
    pub fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        self.core.admit(FrontDoorOp::CommitInfo)?;
        let Some(Fenced { view, .. }) =
            (self.core).try_open_view(self.branch()?, self.reader(), Some(commit))?
        else {
            return Ok(None);
        };
        Ok(view.commit_meta()?.map(CommitRecord::of))
    }
}
