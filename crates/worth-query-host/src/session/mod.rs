//! Sessions: one principal's `'static` handle on one home. A session reads
//! its branch head with the principal's explicit authority (DX-040),
//! commits flat batches, and reaches branches, blobs, secrets, live
//! changes, history and gestures through borrowed sub-handles.

mod blobs;
mod branches;
mod changes;
mod secrets;
mod undo;

use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{KeyedOutcome, KeyedRun, MAIN};

pub use blobs::{BlobUpload, SessionBlobs};
pub use branches::SessionBranches;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, RowChange};
pub use secrets::{reveal_intent, SessionSecrets};
pub use undo::SessionUndo;

use crate::home::{Core, Home, SessionHold};
use crate::read::{PinnedSnapshot, ReadAccess};
use crate::write::{read_record, Batch, CommitRecord, Write};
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
        Ok(Session {
            core: self.core.clone(),
            _hold: hold,
            principal,
            branch: Mutex::new(MAIN),
            program: PhantomData,
        })
    }
}

impl<P> Session<P> {
    /// The principal this session reads and acts as.
    pub fn principal(&self) -> EntityId {
        self.principal
    }

    /// The branch this session reads and commits on.
    pub fn branch(&self) -> Result<BranchId, Error> {
        Ok(*self.branch.lock()?)
    }

    pub(crate) fn move_to(&self, branch: BranchId) -> Result<(), Error> {
        *self.branch.lock()? = branch;
        Ok(())
    }

    /// The home this session belongs to.
    pub fn home(&self) -> Home<P> {
        Home::from_core(self.core.clone())
    }

    /// A flat batch on the session's branch.
    pub fn batch(&self) -> Result<Batch<'_, P>, Error> {
        let mut branch = self.branch()?;
        if let Some(line) = crate::history::diverge(&self.core, branch)? {
            self.move_to(line)?;
            branch = line;
        }
        Ok(Batch::new(&self.core, branch, self.principal))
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

    /// The record of `commit` on the session's branch as the principal may
    /// observe it; `None` when the front door did not make it (merges,
    /// undo, adoption) or its record is not visible.
    pub fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        let snapshot = PinnedSnapshot::<P>::at(&self.core, self.branch()?, self.principal, commit)?;
        read_record(&self.core, &snapshot.pinned().view, commit)
    }

    /// The program rows that differ between `from` and `to` of the
    /// session's history, as the principal may observe them.
    pub fn diff_commits(&self, from: CommitId, to: CommitId) -> Result<Vec<RowChange>, Error> {
        let snapshot = PinnedSnapshot::<P>::at(&self.core, self.branch()?, self.principal, to)?;
        changes_between(&self.core, &snapshot.pinned().view, from)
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
