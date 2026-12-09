//! Sessions: one principal's `'static` handle on one home. A session reads
//! its branch head with the principal's explicit authority (DX-040),
//! commits flat batches, and reaches branches, blobs, secrets, live
//! changes, history and gestures through borrowed sub-handles. It never
//! hands out the home: governance and closing stay with the home's owner.

mod blobs;
mod branches;
mod changes;
mod merges;
mod records;
mod secrets;
mod undo;

use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{KeyedOutcome, KeyedRun, MAIN};

pub use blobs::{BlobSlot, BlobUpload, SessionBlobs};
pub use branches::SessionBranches;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, RowChange};
pub use merges::{MergeApproval, MergeReview};
pub use secrets::{reveal_intent, SecretSlot, SessionSecrets};
pub use undo::SessionUndo;

use crate::home::{Core, Home, SessionHold};
use crate::journal::{self, CommitRecord};
use crate::read::{PinnedSnapshot, ReadAccess};
use crate::write::{Batch, Write};
use crate::Error;

/// One principal's session on a home of program `P`.
pub struct Session<P> {
    pub(crate) core: Arc<Core>,
    _hold: SessionHold,
    principal: EntityId,
    branch: Mutex<BranchId>,
    program: PhantomData<fn() -> P>,
}

impl<P> Home<P> {
    /// A session acting and reading as `principal` on the main branch.
    /// Every read and write it makes is authorized for `principal` alone.
    pub fn session(&self, principal: EntityId) -> Result<Session<P>, Error> {
        let hold = self.core.hold_session()?;
        self.core.occupy(None, Some(MAIN))?;
        Ok(Session {
            core: self.core.clone(),
            _hold: hold,
            principal,
            branch: Mutex::new(MAIN),
            program: PhantomData,
        })
    }
}

impl<P> Drop for Session<P> {
    fn drop(&mut self) {
        if let Ok(branch) = self.branch.lock() {
            // A drop cannot report; `occupy` refuses only on a poisoned
            // lock, whose home must be reopened anyway.
            drop(self.core.occupy(Some(*branch), None));
        }
    }
}

impl<P> Session<P> {
    /// The principal this session reads and acts as.
    pub fn principal(&self) -> EntityId {
        self.principal
    }

    /// The program the home serves: its declarations, never its rows.
    pub fn program(&self) -> &worth_query_decl::ProgramDecl {
        &self.core.program
    }

    /// The branch this session reads and commits on.
    pub fn branch(&self) -> Result<BranchId, Error> {
        Ok(*self.branch.lock()?)
    }

    /// Whether the principal holds `Read` on `branch` itself; a branch
    /// that does not exist is as unreadable as one it may not read.
    pub(crate) fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        match self.core.rel.view(branch, self.principal) {
            Ok(view) => Ok(view.allows_on_branch(worth_authz::Ability::Read)?),
            Err(worth_relational::Error::UnknownBranch(_)) => Ok(false),
            Err(other) => Err(other.into()),
        }
    }

    pub(crate) fn move_to(&self, branch: BranchId) -> Result<(), Error> {
        let mut held = self.branch.lock()?;
        self.core.occupy(Some(*held), Some(branch))?;
        *held = branch;
        Ok(())
    }

    /// A flat batch on the session's branch.
    pub fn batch(&self) -> Result<Batch<'_, P>, Error> {
        Ok(Batch::new(&self.core, self.branch()?, self.principal))
    }

    /// Runs `write` at most once per idempotency `key`: a retry of the same
    /// request replays the first outcome, a reuse of the key for another
    /// request or principal is a conflict.
    pub fn run_with_key<R>(
        &self,
        key: [u8; 32],
        request: [u8; 32],
        write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<KeyedOutcome<R>, Error> {
        let branch = self.branch()?;
        let run = KeyedRun::new(branch, self.principal, key, request, self.core.now()?);
        crate::write::run_keyed(&self.core, (branch, self.principal), run, write)
    }

    /// The journal entry of `commit` on the session's branch as the
    /// principal may observe it: `None` when the commit is not in the
    /// branch's history, the principal may not read the branch, or the
    /// front door did not land it.
    pub fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        self.core.admit()?;
        journal::read(&self.core, self.branch()?, self.principal, commit)
    }

    /// The program rows that differ between `from` and `to` of the
    /// session's history, as the principal may observe them.
    pub fn diff_commits(&self, from: CommitId, to: CommitId) -> Result<Vec<RowChange>, Error> {
        let snapshot = PinnedSnapshot::<P>::at(&self.core, self.branch()?, self.principal, to)?;
        let all = changes_between(&self.core, &snapshot.pinned().view, from, usize::MAX)?;
        Ok(all.unwrap_or_default())
    }

    pub fn branches(&self) -> SessionBranches<'_, P> {
        SessionBranches::new(self)
    }

    pub fn blobs(&self) -> SessionBlobs<'_, P> {
        SessionBlobs::new(self)
    }

    /// The history tree: undo, redo, line checkout and bookmarks.
    pub fn history(&self) -> SessionUndo<'_, P> {
        SessionUndo::new(self)
    }

    pub fn secrets(&self) -> SessionSecrets<'_, P> {
        SessionSecrets::new(self)
    }
}

impl<P> ReadAccess<P> for Session<P> {
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, self.branch()?, self.principal)
    }
}
