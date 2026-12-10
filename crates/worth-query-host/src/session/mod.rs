//! Sessions: one principal's `'static` handle on one home. A session reads
//! its branch head with the principal's explicit authority (DX-040),
//! commits flat batches, and reaches branches, blobs, secrets, live
//! changes, history and gestures through borrowed sub-handles. It never
//! hands out the home: governance and closing stay with the home's owner.

mod blobs;
mod branches;
mod changes;
mod log;
mod merges;
mod records;
mod secrets;
mod undo;

use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use worth_authz::PurposeId;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{Declares, WorthAction};
use worth_relational::{Reader, SessionHold, MAIN};

pub use blobs::{BlobSlot, BlobUpload, SessionBlobs};
pub use branches::SessionBranches;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, RowChange};
pub use log::CommitLogPage;
pub use merges::{MergeApproval, MergeReview};
pub use secrets::{reveal_intent, SecretSlot, SessionSecrets};
pub use undo::SessionUndo;

use crate::home::{Core, Home, Standing};
use crate::journal::{self, CommitRecord};
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, ReadAccess};
use crate::write::{action_intent, ActionRun, Batch, KeyedCall, KeyedRunOutcome, RunKey, Write};
use crate::Error;

/// One principal's session on a home of program `P`.
pub struct Session<P> {
    pub(crate) core: Arc<Core>,
    _hold: SessionHold,
    principal: EntityId,
    purpose: Option<PurposeId>,
    standing: Mutex<Standing>,
    program: PhantomData<fn() -> P>,
}

impl<P> Home<P> {
    /// A session acting and reading as `principal` on the main branch.
    /// Every read and write it makes is authorized for `principal` alone.
    pub fn session(&self, principal: EntityId) -> Result<Session<P>, Error> {
        self.core.admit(FrontDoorOp::OpenSession)?;
        let hold = self.core.rel.hold_session()?;
        Ok(Session {
            standing: Mutex::new(Standing::on(&self.core, MAIN)),
            core: self.core.clone(),
            _hold: hold,
            principal,
            purpose: None,
            program: PhantomData,
        })
    }
}

impl<P> Session<P> {
    /// The principal this session reads and acts as.
    pub fn principal(&self) -> EntityId {
        self.principal
    }

    /// The same session reading for `purpose`: allow grants and path rules
    /// bound to a purpose open their rights only while the session reads
    /// for it (a deny binds whatever the purpose), and every
    /// snapshot, aggregate, stream and watch it opens from now on is
    /// disclosed, and fenced, under the posture of that purpose. Handles
    /// opened before stay bound to the purpose they were disclosed for.
    #[must_use]
    pub fn with_purpose(mut self, purpose: Option<PurposeId>) -> Self {
        self.purpose = purpose;
        self
    }

    /// The purpose this session reads for, if any.
    pub fn purpose(&self) -> Option<PurposeId> {
        self.purpose
    }

    /// The principal reading for the session's purpose.
    pub(crate) fn reader(&self) -> Reader {
        Reader::new(self.principal).for_purpose(self.purpose)
    }

    /// The program the home serves: its declarations, never its rows.
    pub fn program(&self) -> &worth_query_decl::ProgramDecl {
        &self.core.program
    }

    /// The branch this session reads and commits on.
    pub fn branch(&self) -> Result<BranchId, Error> {
        Ok(self.standing.lock()?.branch())
    }

    /// Whether the principal may enter `branch`; a branch that does not
    /// exist is as unreadable as one it may not enter.
    pub(crate) fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        match self.core.fenced_read(branch, self.reader(), None) {
            Ok(fenced) => Ok(fenced.view.allows_on_branch(worth_authz::Ability::Enter)?),
            Err(Error::Relational(refused))
                if matches!(*refused, worth_relational::Error::UnknownBranch(_)) =>
            {
                Ok(false)
            }
            Err(other) => Err(other),
        }
    }

    pub(crate) fn move_to(&self, branch: BranchId) -> Result<(), Error> {
        *self.standing.lock()? = Standing::on(&self.core, branch);
        Ok(())
    }

    /// A flat batch on the session's branch.
    pub fn batch(&self) -> Result<Batch<'_, P>, Error> {
        Ok(Batch::new(&self.core, self.branch()?, self.principal))
    }

    /// Runs `write` at most once per idempotency `key`: a retry of the same
    /// request replays the first outcome, a reuse of the key for another
    /// request or principal is a conflict, and a windowed key issued
    /// before the retention watermark with no receipt is refused as
    /// [`Error::IdempotencyUnknown`], never run twice.
    pub fn run_with_key<R>(
        &self,
        key: RunKey,
        request: [u8; 32],
        write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<KeyedRunOutcome<R>, Error> {
        let call = KeyedCall {
            target: (self.branch()?, self.principal),
            key,
            request,
            action: None,
        };
        crate::write::run_keyed(&self.core, call, write)
    }

    /// [`Session::run_with_key`] as declared action `A` on `subject`: the
    /// run writes only what `A` declares and, when `A`'s posture is
    /// external, sends its effects in its own commit; a replay reports
    /// each one's live ledger state. An action demanding a step-up proof
    /// runs through a batch instead.
    pub fn run_action_with_key<A: WorthAction, R>(
        &self,
        (key, request): (RunKey, [u8; 32]),
        subject: EntityId,
        write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<KeyedRunOutcome<R>, Error>
    where
        P: Declares<A>,
    {
        let branch = self.branch()?;
        let declared = (A::ACTION, subject, action_intent::<A>(subject));
        let run = ActionRun::admit(&self.core, (branch, self.principal), declared, None)?;
        let call = KeyedCall {
            target: (branch, self.principal),
            key,
            request,
            action: Some(run.decl()),
        };
        crate::write::run_keyed(&self.core, call, write)
    }

    /// The journal entry of `commit` on the session's branch as the
    /// principal may observe it: `None` when the commit is not in the
    /// branch's history, the principal may not read the branch, or the
    /// front door did not land it.
    pub fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        self.core.admit(FrontDoorOp::CommitInfo)?;
        journal::read(&self.core, self.branch()?, self.reader(), commit)
    }

    /// Pins `commit` of the session's branch history as the principal may
    /// observe it now: what [`ReadAccess::pin`] would have pinned had it
    /// been taken there, disclosed under the authority that stands today.
    /// A commit not in the branch's history refuses.
    pub fn pin_at(&self, commit: CommitId) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::at(&self.core, self.branch()?, self.reader(), commit)
    }

    /// The program rows that differ between `from` and `to` of the
    /// session's history, as the principal may observe them.
    pub fn diff_commits(&self, from: CommitId, to: CommitId) -> Result<Vec<RowChange>, Error> {
        let snapshot = PinnedSnapshot::<P>::at(&self.core, self.branch()?, self.reader(), to)?;
        let all = changes_between(&self.core, &*snapshot.pinned().view()?, from, usize::MAX)?;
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
        PinnedSnapshot::head(&self.core, self.branch()?, self.reader())
    }
}
