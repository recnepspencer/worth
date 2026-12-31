//! First-parent history. Each page uses one view and one release fence.
use super::Session;
use crate::{home::Fenced, Error};
use worth_authz::{DisclosedField, GateId};
use worth_home::TransactionKind;
use worth_id::CommitId;
use worth_relational::DisclosedCommit;
use worth_value::Timestamp;

/// Bounds the commits one page walks past without an account.
const UNACCOUNTED_PER_PAGE: usize = 256;

/// One commit the front door landed, as its reader may observe it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord(DisclosedCommit);

impl CommitRecord {
    pub(crate) fn of(account: DisclosedCommit) -> Self {
        Self(account)
    }
    pub fn signed_merge_digest(&self) -> Option<crate::ApprovalDigest> {
        self.0.signed.map(crate::ApprovalDigest::from_bytes)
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

impl<P> Session<P> {
    /// First-parent history newest first, starting just after the previous cursor.
    #[inline]
    pub fn commit_log(
        &self,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<CommitLogPage, Error> {
        self.inner.commit_log(after, limit)
    }
    /// Only a readable front-door commit in this branch's history has an account.
    #[inline]
    pub fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        self.inner.commit_info(commit)
    }
}

impl crate::session::SessionCore {
    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error> {
        self.core.require_open()?;
        let Some(fenced) = (self.core).try_open_view(self.branch()?, self.reader(), None)? else {
            return Ok(CommitLogPage {
                records: Vec::new(),
                next: None,
            });
        };
        self.core
            .release_through(&fenced.view, || page(&fenced.view, after, limit))
    }

    fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        self.core.require_open()?;
        let Some(Fenced { view, .. }) =
            (self.core).try_open_view(self.branch()?, self.reader(), Some(commit))?
        else {
            return Ok(None);
        };
        self.core
            .release_through(&view, || Ok(view.commit_meta()?.map(CommitRecord::of)))
    }
}

impl<P> crate::PinnedSnapshot<P> {
    /// First-parent history at this pin, disclosed under current authority.
    #[inline]
    pub fn commit_log(
        &self,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<CommitLogPage, Error> {
        self.inner.commit_log(after, limit)
    }

    /// The disclosed account of this commit, if the front door landed it.
    #[inline]
    pub fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.inner.commit_info()
    }

    #[inline]
    pub fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.inner.tag(slot)
    }
}

impl crate::read::PinnedCore {
    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error> {
        self.pinned()?.read(|view| Ok(page(view, after, limit)?))
    }

    fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.pinned()?
            .read(|view| Ok(view.commit_meta()?.map(CommitRecord::of)))
    }

    fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.pinned()?.read(|view| Ok(view.branch_tag(slot)?))
    }
}

pub(super) fn page(
    view: &worth_relational::ReadView,
    after: Option<CommitId>,
    limit: usize,
) -> Result<CommitLogPage, worth_relational::Error> {
    let log = view.commit_log(after, limit, UNACCOUNTED_PER_PAGE)?;
    Ok(CommitLogPage {
        records: log.commits.into_iter().map(CommitRecord::of).collect(),
        next: log.next,
    })
}
