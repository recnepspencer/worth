//! Live change streams. A stream follows one branch as one principal sees
//! it: `on_dirty` wakes the caller when a commit lands, and `poll`
//! classifies every program row that changed since the last poll as
//! inserted, updated (with an aspect mask) or removed, disclosed to the
//! principal (S8). Undelivered deltas are bounded in bytes before any is
//! buffered (each written row counts as one change); a stream that falls
//! further behind (or whose branch was rewound under it) reports
//! itself lagged and resumes from the head.

use std::sync::Arc;

use worth_id::{BranchId, CommitId};
use worth_relational::{Reader, Subscription};

use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::session::{changes_between, RowChange, Session};
use crate::Error;

/// What one poll of a change stream delivered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChangeDelivery {
    /// Every row that changed since the previous poll.
    Changes(Vec<RowChange>),
    /// The stream fell behind by `missed` commits (or more bytes than its
    /// window holds) and resumed from the head; re-read what it shows.
    Lagged { missed: u64 },
}

/// One principal's change stream over one branch.
pub struct ChangeStream {
    core: Arc<Core>,
    subscription: Subscription,
    branch: BranchId,
    reader: Reader,
    seen: CommitId,
}

impl<P> Session<P> {
    /// A change stream over the session's branch from its head now.
    pub fn subscribe_changes(&self) -> Result<ChangeStream, Error> {
        let (branch, reader) = (self.branch()?, self.reader());
        self.core.admit(FrontDoorOp::Subscribe)?;
        self.core.entered_read(branch, reader, None)?;
        let subscription = self.core.rel.subscribe(branch, reader)?;
        let seen = self.core.rel.branch(branch)?.head();
        Ok(ChangeStream {
            core: self.core.clone(),
            subscription,
            branch,
            reader,
            seen,
        })
    }
}

impl ChangeStream {
    /// Calls `wake` whenever a commit lands on the branch; `wake` should
    /// only schedule a poll.
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        Ok(self.subscription.on_dirty(wake)?)
    }

    pub fn poll(&mut self) -> Result<ChangeDelivery, Error> {
        // Refused once the reader may no longer enter the branch, before
        // anything is told: not a lag, not even that nothing changed.
        self.core.entered_read(self.branch, self.reader, None)?;
        let (commits, lagged) = self.subscription.poll()?;
        let head = self.core.rel.branch(self.branch)?.head();
        if lagged > 0 {
            self.seen = head;
            return Ok(ChangeDelivery::Lagged { missed: lagged });
        }
        if commits.is_empty() || head == self.seen {
            return Ok(ChangeDelivery::Changes(Vec::new()));
        }
        // Refused once the reader may no longer enter the branch.
        let view = match self.core.entered_read(self.branch, self.reader, Some(head)) {
            Ok(fenced) => fenced.view,
            Err(Error::Relational(refused))
                if matches!(*refused, worth_relational::Error::UnknownCommit(_)) =>
            {
                return self.resync(head, commits.len())
            }
            Err(other) => return Err(other),
        };
        let limit = usize::try_from(self.core.config.change_bytes).unwrap_or(usize::MAX)
            / std::mem::size_of::<RowChange>();
        let changes = match changes_between(&self.core, &view, self.seen, limit) {
            Ok(Some(changes)) => changes,
            Ok(None) => return self.resync(head, commits.len()),
            Err(Error::Relational(error))
                if matches!(*error, worth_relational::Error::UnknownCommit(_)) =>
            {
                return self.resync(head, commits.len())
            }
            Err(other) => return Err(other),
        };
        self.seen = head;
        Ok(ChangeDelivery::Changes(changes))
    }

    fn resync(&mut self, head: CommitId, missed: usize) -> Result<ChangeDelivery, Error> {
        self.seen = head;
        Ok(ChangeDelivery::Lagged {
            missed: worth_id::usize_to_u64(missed),
        })
    }
}
