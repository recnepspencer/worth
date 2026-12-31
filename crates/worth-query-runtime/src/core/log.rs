//! First-parent commit log paging over one disclosed view and release fence.

use std::sync::Arc;

use worth_authz::{DisclosedField, GateId};
use worth_home::TransactionKind;
use worth_id::{BranchId, CommitId};
use worth_merge::ApprovalDigest;
use worth_relational::{DisclosedCommit, ReadView, Reader};
use worth_value::Timestamp;

use super::Core;
use crate::Error;

/// Bounds the commits one page walks past without an account.
const UNACCOUNTED_PER_PAGE: usize = 256;

/// One commit the front door landed, as its reader may observe it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord(DisclosedCommit);

impl CommitRecord {
    pub fn of(account: DisclosedCommit) -> Self {
        Self(account)
    }
    pub fn signed_merge_digest(&self) -> Option<ApprovalDigest> {
        self.0.signed.map(ApprovalDigest::from_bytes)
    }
    pub fn commit(&self) -> CommitId {
        self.0.commit
    }
    pub fn kind(&self) -> TransactionKind {
        self.0.kind.into()
    }
    /// The commit's parents: the branch head it was made on first, a merged source second.
    pub fn parents(&self) -> &[CommitId] {
        &self.0.parents
    }
    pub fn timestamp(&self) -> Timestamp {
        self.0.at
    }
    /// The committing principal, withheld from a reader without `ReadSensitive` on the branch.
    pub fn actor(&self) -> &DisclosedField {
        &self.0.actor
    }
    /// The commit picked, reverted or reapplied.
    pub fn replayed_from(&self) -> Option<CommitId> {
        self.0.replayed_from
    }
    /// Branch readers see this text regardless of access to individual rows.
    pub fn summary(&self) -> &str {
        &self.0.summary
    }
    /// The approvers whose recorded approvals a merge counted, each withheld as the actor is.
    pub fn approvers(&self) -> &[DisclosedField] {
        &self.0.approvers
    }
    /// The gates and approval rules the committing principal bypassed.
    pub fn bypassed(&self) -> &[GateId] {
        &self.0.bypassed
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

pub fn page(
    view: &ReadView,
    after: Option<CommitId>,
    limit: usize,
) -> Result<CommitLogPage, worth_relational::Error> {
    let log = view.commit_log(after, limit, UNACCOUNTED_PER_PAGE)?;
    Ok(CommitLogPage {
        records: log.commits.into_iter().map(CommitRecord::of).collect(),
        next: log.next,
    })
}

pub fn history_page(
    core: &Arc<Core>,
    branch: BranchId,
    reader: Reader,
    after: Option<CommitId>,
    limit: usize,
) -> Result<CommitLogPage, Error> {
    core.require_open()?;
    let fenced = core.open_view(branch, reader, None)?;
    core.release_through(&fenced.view, || page(&fenced.view, after, limit))
}

pub fn session_history_page(
    core: &Arc<Core>,
    branch: BranchId,
    reader: Reader,
    after: Option<CommitId>,
    limit: usize,
) -> Result<CommitLogPage, Error> {
    core.require_open()?;
    let Some(fenced) = core.try_open_view(branch, reader, None)? else {
        return Ok(CommitLogPage {
            records: Vec::new(),
            next: None,
        });
    };
    core.release_through(&fenced.view, || page(&fenced.view, after, limit))
}
