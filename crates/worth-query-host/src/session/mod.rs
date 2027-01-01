//! Sessions: one principal's `'static` handle on one home. A session reads its branch head with
//! the principal's explicit authority (DX-040), writes through declared actions, and reaches
//! branches, blobs, secrets, live changes, history, gestures and its own delegated governance
//! directly. It never hands out the home: the root governance plane and
//! closing stay with the home's owner.

mod approval;
mod blobs;
mod branches;
mod conflict;
mod durability;
mod gesture;
mod governance;
mod landing;
mod merges;
mod preview;
mod records;
mod refs;
mod review;
mod secrets;
mod shared;
mod signed;
mod supply;
mod tags;
mod undo;
mod watches;

use std::{
    marker::PhantomData,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use worth_authz::{Ability, GrantTarget, PurposeId};
use worth_home::SessionHold;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::lowering::{Action, Declares, ProgramScope, ProjectResources};
use worth_relational::{BranchHead, ExpectedSharingToken, Reader, MAIN};

pub use approval::Approval;
pub use blobs::BlobUpload;
pub use branches::SessionBranches;
pub use conflict::{Conflict, ConflictSeal, HistoryOperation, Resolution, ReviewTarget};
pub use landing::LandingOutcome;
pub use refs::RefTransaction;
pub use review::ConflictReview;
pub use secrets::reveal_intent;
pub(crate) use shared::{changed_fields, PageRows, Point, SharedPage, Transition};
pub use signed::{SignedMergePlan, SignedMergePreparation, StagedSignedMerge};
pub use undo::SessionHistory;

pub(crate) use watches::{LiveId, Watches};

use crate::{
    home::{Core, Home, Standing},
    read::{Explained, Read, ReadHead, Refused},
    write::{Acted, InstalledAction, Run},
    Error,
};

/// One principal's session on a home of program `P`.
/// Reviewers call `Session::inspect_signed_merge` before voting. The original
/// publisher prepares and consumes the stage. After losing a reply, use
/// `Session::signed_merge_status` with the original ticket and digest.
pub struct Session<P: ProgramScope> {
    pub(crate) inner: SessionCore,
    pub(crate) resources: Arc<OnceLock<P::Resources>>,
    gesture: Option<gesture::Gesture>,
    program: PhantomData<fn(P) -> P>,
}

pub(crate) struct SessionCore {
    pub(crate) core: Arc<Core>,
    hold: Arc<SessionHold>,
    actor: Reader,
    standing: Arc<Mutex<Standing>>,
    moves: std::sync::OnceLock<worth_signal::SharedWindow<BranchId>>,
    pub(crate) watches: Arc<Mutex<Watches>>,
}

impl<P: ProgramScope> Home<P> {
    /// A session acting and reading as `principal` on the main branch.
    /// Every read and write it makes is authorized for `principal` alone.
    #[inline]
    pub fn session(&self, principal: EntityId) -> Result<Session<P>, Error> {
        Ok(Session {
            inner: SessionCore::open(&self.core, principal)?,
            resources: self.resources.clone(),
            gesture: None,
            program: PhantomData,
        })
    }
}

impl SessionCore {
    pub(crate) fn open(core: &Arc<Core>, principal: EntityId) -> Result<Self, Error> {
        core.require_open()?;
        let hold = core.rel.hold_session()?;
        Ok(SessionCore {
            watches: Arc::default(),
            standing: Arc::new(Mutex::new(Standing::on(core, MAIN))),
            moves: std::sync::OnceLock::new(),
            core: core.clone(),
            hold: Arc::new(hold),
            actor: Reader::new(principal),
        })
    }

    pub(crate) fn branch_moves_cursor(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.branch_moves()
    }
}

pub(crate) use merges::{divergence as branch_divergence, saved_review};

/// Target for [`Session::pin_at`]: a specific commit on the current branch
/// or the head of another readable branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinTarget {
    /// Pin a specific commit in the current branch's history.
    Commit(CommitId),
    /// Pin the head of another readable branch without switching this session.
    Branch(BranchId),
}

impl<P: ProgramScope> Session<P> {
    #[inline]
    pub(crate) fn resources_ref(&self) -> Result<&P::Resources, Error> {
        self.resources.get().ok_or_else(|| {
            Error::unsupported(
                "resources",
                "home resources are not yet initialized; finish HomeBuilder::open before running actions",
            )
        })
    }

    /// Start with the same principal, purpose and branch. Subsequent switches
    /// and purpose changes stay local to each handle.
    #[inline]
    pub fn part<M>(&self) -> Session<M>
    where
        P: worth_query_decl::lowering::Contains<M>,
        M: worth_query_decl::lowering::WorthPart + ProjectResources<P>,
    {
        let projected = Arc::new(OnceLock::new());
        if let Some(res) = self.resources.get() {
            projected.get_or_init(|| M::project_resources(res));
        }
        Session {
            inner: self.inner.part(),
            resources: projected,
            gesture: None,
            program: PhantomData,
        }
    }

    /// The principal this session reads and acts as.
    #[inline]
    pub fn principal(&self) -> EntityId {
        self.inner.principal()
    }
    /// The same session acting for `purpose`. An allow grant or path rule bound to a purpose
    /// opens only while the session acts for it, and never a right to change a row, a head or a
    /// protection: those are judged for no purpose, as is a domain ability an action requires. A deny
    /// binds whatever the purpose. Every read, gate, aggregate, stream and watch the session
    /// opens from now on, its writes' own reads among them, is disclosed and fenced for that
    /// purpose. Existing handles retain their opening purpose, except displays,
    /// which withdraw on the next poll and follow the session's new reader.
    #[must_use]
    #[inline]
    pub fn with_purpose(mut self, purpose: Option<PurposeId>) -> Self {
        self.inner.set_purpose(purpose);
        self
    }
    /// The purpose this session acts for, if any.
    #[inline]
    pub fn purpose(&self) -> Option<PurposeId> {
        self.inner.purpose()
    }
    /// The principal acting for the session's purpose: who every read and
    /// write of the session is authorized for.
    #[inline]
    pub(crate) fn reader(&self) -> Reader {
        self.inner.reader()
    }
    /// The program the home serves: its declarations, never its rows.
    #[inline]
    pub fn program(&self) -> &worth_query_decl::ProgramDecl {
        self.inner.program()
    }
    /// The branch this session reads and commits on.
    #[inline]
    pub fn current_branch(&self) -> Result<BranchId, Error> {
        self.inner.current_branch()
    }
    /// Whether the principal may enter `branch`; a branch that does not
    /// exist is as unreadable as one it may not enter.
    #[inline]
    pub(crate) fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        self.inner.readable(branch)
    }
    /// Where the session stands, for a live handle to follow it onto the branch it switches to;
    /// once the session is gone, the handle stays on the branch it stood on last.
    #[inline]
    pub(crate) fn standing(&self) -> Weak<Mutex<Standing>> {
        self.inner.standing()
    }
    /// Moves the session to where `target` already stands, so the branch
    /// cannot be retired on the way.
    #[inline]
    pub(crate) fn settle(&self, target: Standing) -> Result<(), Error> {
        self.inner.settle(target)
    }

    /// A competing session switch must not be overwritten by a late redo.
    #[inline]
    fn settle_from(&self, target: Standing, from: Option<BranchId>) -> Result<(), Error> {
        self.inner.settle_from(target, from)
    }
    /// Run an installed declared action (`Run::fresh`, `Run::approved`, or
    /// `Run::reviewed`). The action's subject is derived from its declared
    /// `subject = field` (defaulting to this session's principal). A matching
    /// keyed replay returns its receipt without re-running the action.
    #[inline]
    pub fn act<A: InstalledAction<P>>(
        &self,
        run: Run<'_, A>,
    ) -> Result<Acted<A::Output>, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        self.act_checked::<A, A::Refusal>(run, |_| Ok(()))
    }

    /// Run an installed declared action with a pre-commit `&A::Output`
    /// validation hook (e.g. HTTP response-shape verification) that aborts
    /// before committing on refusal. Receives no `Draft`.
    #[inline]
    pub fn act_checked<A: InstalledAction<P>, E: From<A::Refusal> + From<Error>>(
        &self,
        run: Run<'_, A>,
        mut check: impl FnMut(&A::Output) -> Result<(), E>,
    ) -> Result<Acted<A::Output>, E>
    where
        P: Declares<Action, A>,
    {
        let branch = self.current_branch()?;
        let resources = self.resources_ref()?;
        let mut request = run.resolve(&self.inner.core, branch, self.principal())?;
        let subject = request.subject;
        crate::write::act(
            &self.inner.core,
            resources,
            (branch, self.inner.actor),
            (subject, request.intent, request.proof, request.reviewed),
            request.approved,
            request.repeat,
            &mut |draft| request.apply(draft, resources, &mut check),
            None,
        )
    }
    /// The current position for history and conditional deletion, including previews.
    #[inline]
    pub fn branch_head(&self) -> Result<BranchHead, Error> {
        self.inner.head_token()
    }
    #[inline]
    pub(crate) fn expected_sharing_inner(&self) -> Result<ExpectedSharingToken, Error> {
        self.inner.expected_sharing()
    }
    /// The one read door: pins the session's branch head as the principal observes it. Every
    /// typed read is a [`ReadHead`]'s, answered from the one commit it pinned.
    #[inline]
    pub fn pin(&self) -> Result<ReadHead<P>, Error> {
        self.inner.pin().map(ReadHead::from_inner)
    }
    #[inline]
    pub(crate) fn has_unrestricted_read_disclosure_inner(&self) -> Result<bool, Error> {
        self.inner.has_unrestricted_read_disclosure()
    }
    /// Pins either a historical commit on the current branch or another readable branch head.
    #[inline]
    pub fn pin_at(&self, target: PinTarget) -> Result<ReadHead<P>, Error> {
        match target {
            PinTarget::Commit(commit) => ReadHead::at(
                &self.inner.core,
                self.current_branch()?,
                self.reader(),
                commit,
            ),
            PinTarget::Branch(branch) => ReadHead::head(&self.inner.core, branch, self.reader()),
        }
    }
    /// Evaluate a function read against the current branch head.
    pub fn read<Q: Read<P>>(&self, query: Q) -> Result<Q::Output, Refused> {
        self.pin()?.read(query)
    }

    /// Require an exact trace of the fields and relationships the function observed.
    pub fn read_with_explain<Q: Read<P>>(&self, query: Q) -> Result<Explained<Q::Output>, Refused> {
        self.pin()?.read_with_explain(query)
    }

    /// Whether the principal may exercise `ability` on `target` now.
    #[inline]
    pub fn can(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.inner.can(ability, target)
    }
    #[inline]
    pub fn branches(&self) -> SessionBranches<'_, P> {
        SessionBranches::new(self)
    }
}

mod standing;

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// Commit installed actions atomically and return new row IDs in insertion order.
    pub fn batch(&self, batch: crate::Batch<P>) -> Result<crate::Acted<Vec<EntityId>>, Error> {
        batch.execute(
            &self.inner.core,
            self.resources_ref()?,
            (self.current_branch()?, self.reader()),
            self.principal(),
        )
    }
}
