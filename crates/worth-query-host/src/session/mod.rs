//! Sessions: one principal's `'static` handle on one home. A session reads its branch head with
//! the principal's explicit authority (DX-040), writes through declared actions, and reaches
//! branches, blobs, secrets, live changes, history, gestures and its own delegated governance
//! through borrowed sub-handles. It never hands out the home: the root governance plane and
//! closing stay with the home's owner.

mod approval;
mod attributed;
mod blobs;
mod branches;
mod changes;
mod cherry_pick;
mod durability;
mod governance;
mod isolated;
mod landing;
mod log;
mod merges;
mod observed;
mod preview;
mod records;
mod refs;
mod replica;
mod resolutions;
mod revert;
mod review;
mod secrets;
mod shared;
mod signed;
pub use signed::{
    SignedMergePlan, SignedMergePreparation, SignedMergeReceipt, SignedMergeStatus,
    StagedSignedMerge,
};
mod supply;
mod tags;
mod undo;
mod watches;

use std::{
    marker::PhantomData,
    sync::{Arc, Mutex, Weak},
};
use worth_authz::{Ability, FreshAuthProof, GrantTarget, PurposeId};
use worth_home::SessionHold;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{Action, Declares, Latest, Reviewed, WorthAction};
use worth_relational::{BranchHead, ExpectedSharingToken, Reader, MAIN};

pub use approval::{ActionPlan, Approval};
pub use attributed::{FieldConflict, LandedEdge, LandedRow};
pub use blobs::SessionBlobs;
pub use branches::SessionBranches;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, EdgeChange, RowChange};
pub use cherry_pick::{CherryPickReview, InspectedCherryPick};
pub use governance::DelegatedGovernance;
pub use landing::LandingOutcome;
pub use log::{CommitLogPage, CommitRecord};
pub use refs::RefTransaction;
pub use resolutions::{DerivedConflict, LifecycleConflict, MergeConflict};
pub use revert::{InspectedRevert, RevertReview, RevertSide};
pub use review::{MergeReview, Reopened};
pub use secrets::{reveal_intent, SessionSecrets};
pub(crate) use shared::{changed_fields, PageRows, Point, SharedPage, Transition};
pub use tags::TagChange;
pub use undo::SessionUndo;
pub use watches::LiveId;
pub(crate) use watches::Watches;

use crate::{
    home::{Core, Home, InspectionRevision, Standing},
    read::PinnedSnapshot,
    write::{Acted, Draft, Run},
    Error,
};

/// One principal's session on a home of program `P`.
/// Reviewers call [`Self::inspect_signed_merge`] before voting. The original
/// publisher prepares and consumes the stage. After losing a reply, use
/// [`Self::signed_merge_status`] with the original ticket and digest.
pub struct Session<P> {
    pub(crate) inner: SessionCore,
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

impl<P> Home<P> {
    /// Read the selected journal and the earliest access boundary of
    /// every branch name the inspector can display.
    #[inline]
    pub fn inspection_revision(&self, session: &Session<P>) -> Result<InspectionRevision, Error> {
        self.core.inspection_revision(&session.inner)
    }
    /// A session acting and reading as `principal` on the main branch.
    /// Every read and write it makes is authorized for `principal` alone.
    #[inline]
    pub fn session(&self, principal: EntityId) -> Result<Session<P>, Error> {
        Ok(Session {
            inner: self.core.session(principal)?,
            program: PhantomData,
        })
    }
}

impl Core {
    fn session(self: &Arc<Self>, principal: EntityId) -> Result<SessionCore, Error> {
        self.require_open()?;
        let hold = self.rel.hold_session()?;
        Ok(SessionCore {
            watches: Arc::default(),
            standing: Arc::new(Mutex::new(Standing::on(self, MAIN))),
            moves: std::sync::OnceLock::new(),
            core: self.clone(),
            hold: Arc::new(hold),
            actor: Reader::new(principal),
        })
    }

    fn inspection_revision(
        self: &std::sync::Arc<Self>,
        session: &crate::session::SessionCore,
    ) -> Result<InspectionRevision, Error> {
        if !std::sync::Arc::ptr_eq(self, &session.core) {
            return Err(Error::ForeignView);
        }
        self.require_open()?;
        let branch = session.branch()?;
        let view = self.open_view(branch, session.reader(), None)?;
        let (catalog, until) = worth_home::HomeRecords::inspection_catalog(&view.view)?;
        Ok(InspectionRevision {
            catalog,
            branch,
            head: view.view.commit(),
            access: view.posture,
            until,
        })
    }
}

impl<P> Session<P> {
    /// Start with the same principal, purpose and branch. Subsequent switches
    /// and purpose changes stay local to each handle.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> Session<M>
    where
        P: worth_query_decl::Contains<M>,
    {
        Session {
            inner: self.inner.part(),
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
    pub fn branch(&self) -> Result<BranchId, Error> {
        self.inner.branch()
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
    /// Follow this session's selection even when neither branch is edited.
    #[inline]
    pub fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.inner.branch_moves()
    }
    /// A cursor follows a specific session, even among identical audiences.
    #[inline]
    pub fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.inner.follows(moves)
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
    /// Runs latest action `A` on `subject` on the session's branch,
    /// writing through `write` only what `A` declares. `A` is admitted first: refused on a
    /// speculative branch when it sends an external effect, and with the fresh `proof` it
    /// demands (issued for [`action_intent`](crate::action_intent)) spent in its own commit.
    /// `run` says whether the call commits anew ([`Run::Fresh`]) or at most once per idempotency
    /// key ([`Run::Keyed`]); a commit another landed before reruns `write` on the new head only
    /// when that commit moved a row `write` read. For actions declared with
    /// `basis = reviewed`, use [`Self::act_reviewed`].
    #[inline]
    pub fn act<A: WorthAction<Basis = Latest>, R>(
        &self,
        run: Run,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<Action, A>,
    {
        self.try_act(run, subject, proof, write)
    }
    /// [`Session::act`] whose writes may refuse with the application's own error `E`: a refusal
    /// `write` raises lands nothing, rolling the draft back, and comes back as raised; a refusal
    /// of the front door comes back through `E`'s `From<Error>`. Name `E` where the call is
    /// made, `session.try_act::<A, _, AppError>(..)`.
    #[inline]
    pub fn try_act<A: WorthAction<Basis = Latest>, R, E: From<Error>>(
        &self,
        run: Run,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.inner.actor);
        let claim = (subject, proof, None);
        crate::write::act(&self.inner.core, target, claim, None, run, &mut write, None)
    }
    /// The current position for history and conditional deletion, including previews.
    #[inline]
    pub fn branch_head(&self) -> Result<BranchHead, Error> {
        self.inner.head_token()
    }
    /// Who the session's branch is shared with now, for
    /// [`SessionBranches::delete_expected`]. The session's own commits leave
    /// it standing; any grant on the branch made or revoked since does not.
    #[inline]
    pub fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.inner.expected_sharing()
    }
    /// Publish once on the revision shown to this actor. Bind all caller inputs
    /// with [`crate::RunKey::with_request`]. An authenticated matching receipt
    /// replays even after movement. A new key never rebases or retries.
    ///
    /// A bare key is refused for an action with declared fields, before the
    /// closure runs. Include every captured input in canonical order. The
    /// session builds the keyed run and binds the action version itself.
    ///
    /// ```
    /// # use worth_query_decl::*;
    /// # use worth_query_host::{Acted, Error, ReviewedHead, RunKey, Session};
    /// # #[derive(WorthSchema)] #[worth(entity="fund.signoff")] pub struct Signoff { pub approved: bool }
    /// # #[derive(WorthAction)] #[worth(action="fund.record", basis=reviewed, writes(Signoff))]
    /// # pub struct Record { pub signoff: EntityRef<Signoff> }
    /// # worth_program! {
    /// #    pub struct Fund; name:"fund.program",entities:[Signoff],actions:[Record],
    /// #    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    /// # }
    /// # fn sign(session: &Session<Fund>, head: &ReviewedHead, key: RunKey,
    /// #         signoff: EntityRef<Signoff>) -> Result<Acted<()>, Error> {
    /// let request = Derivation::application(Record::ACTION.name())
    ///     .fixed(&signoff.id().to_le_bytes())
    ///     .finish();
    /// session.act_reviewed::<Record, _>(
    ///     head, key.with_request(request), signoff.id(), None,
    ///     |d| d.set(signoff, Signoff::APPROVED, true),
    /// )
    /// # }
    /// ```
    #[inline]
    pub fn act_reviewed<A: WorthAction<Basis = Reviewed>, R>(
        &self,
        reviewed: &crate::ReviewedHead,
        key: crate::RunKey,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<Action, A>,
    {
        self.try_act_reviewed(reviewed, key, subject, proof, write)
    }

    /// [`Self::act_reviewed`] with the application's own refusal type.
    #[inline]
    pub fn try_act_reviewed<A: WorthAction<Basis = Reviewed>, R, E: From<Error>>(
        &self,
        reviewed: &crate::ReviewedHead,
        key: crate::RunKey,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.inner.actor);
        let claim = (subject, proof, Some(reviewed));
        let run = key.reviewed::<A>()?;
        crate::write::act(&self.inner.core, target, claim, None, run, &mut write, None)
    }
    /// The one read door: pins the session's branch head as the principal observes it. Every
    /// typed read is a [`PinnedSnapshot`]'s, answered from the one commit it pinned.
    #[inline]
    pub fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        self.inner.pin().map(PinnedSnapshot::from_inner)
    }
    /// [Unrestricted read disclosure](PinnedSnapshot::has_unrestricted_read_disclosure)
    /// on this session's current branch. A principal unable to enter answers false.
    #[inline]
    pub fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.inner.has_unrestricted_read_disclosure()
    }
    /// Pins `branch`'s head as the principal observes it, leaving the session where it stands:
    /// [`Session::pin`] of another branch, admitted as [`SessionBranches::switch`] admits a move
    /// there. A branch the principal may not enter refuses exactly as one the home does not
    /// hold.
    #[inline]
    pub fn pin_branch(&self, branch: BranchId) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.inner.core, branch, self.reader())
    }
    /// Whether the principal may exercise `ability` on `target` now, for drawing a control
    /// enabled; each door still decides when it runs. A branch target is decided by its branch
    /// grants and the protection and preconditions its door also checks, a delete also needing
    /// the session to find the branch as it reads; a row or scope target on the session's branch
    /// by the row grants, once the principal may enter the branch to read or commit to it to
    /// change rows (a write also needing the branch open to direct writes). The abilities that only
    /// disclose (and domain abilities) are decided for the session's purpose, every other one as
    /// for none. A branch or row the principal may not see answers `false` exactly as one that
    /// does not exist.
    #[inline]
    pub fn can(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.inner.can(ability, target)
    }
    /// Pins `commit` of the session's branch history as the principal may observe it now: what
    /// [`Session::pin`] would have pinned had it been taken there, disclosed under the authority
    /// that stands today. A commit not in the branch's history refuses.
    #[inline]
    pub fn pin_at(&self, commit: CommitId) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::at(&self.inner.core, self.branch()?, self.reader(), commit)
    }
    #[inline]
    pub fn branches(&self) -> SessionBranches<'_, P> {
        SessionBranches::new(self)
    }
    #[inline]
    pub fn blobs(&self) -> SessionBlobs<'_, P> {
        SessionBlobs::new(self)
    }
    /// The history tree: undo, redo, line checkout and bookmarks.
    #[inline]
    pub fn history(&self) -> SessionUndo<'_, P>
    where
        P: worth_query_decl::WorthProgram,
    {
        SessionUndo::new(self)
    }
    #[inline]
    pub fn secrets(&self) -> SessionSecrets<'_, P> {
        SessionSecrets::new(self)
    }
    /// The grants and memberships the principal changes on its own authority: delegating what it
    /// holds, revoking what it protects or delegated, and managing the groups it protects.
    #[inline]
    pub fn governance(&self) -> DelegatedGovernance<'_, P>
    where
        P: worth_query_decl::WorthProgram,
    {
        DelegatedGovernance::new(self)
    }
}

impl SessionCore {
    fn part(&self) -> Self {
        let standing = self
            .standing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            core: self.core.clone(),
            hold: self.hold.clone(),
            actor: self.actor,
            standing: Arc::new(Mutex::new(standing.duplicate())),
            moves: std::sync::OnceLock::new(),
            watches: Arc::default(),
        }
    }

    fn set_purpose(&mut self, purpose: Option<PurposeId>) {
        self.actor = self.actor.for_purpose(purpose);
        self.standing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .purpose = purpose;
    }

    pub(super) fn require_branch(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.core.require_open()?;
        self.core.require(branch, self.reader(), ability)
    }
    fn pin(&self) -> Result<crate::read::PinnedCore, Error> {
        crate::read::PinnedCore::head(&self.core, self.branch()?, self.reader())
    }

    pub(crate) fn principal(&self) -> EntityId {
        self.actor.principal()
    }

    pub(crate) fn purpose(&self) -> Option<PurposeId> {
        self.actor.purpose()
    }

    pub(crate) fn reader(&self) -> Reader {
        self.actor
    }

    fn program(&self) -> &worth_query_decl::ProgramDecl {
        &self.core.program
    }

    pub(crate) fn branch(&self) -> Result<BranchId, Error> {
        Ok(self.standing.lock()?.branch())
    }

    pub(crate) fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.core.try_open_view(branch, self.actor, None)?.is_some())
    }

    pub(crate) fn standing(&self) -> Weak<Mutex<Standing>> {
        Arc::downgrade(&self.standing)
    }

    fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.moves
            .get_or_init(|| worth_signal::SharedWindow::new(std::num::NonZeroUsize::MIN))
            .cursor()
    }

    fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.moves.get().is_some_and(|window| window.owns(moves))
    }

    pub(crate) fn settle(&self, target: Standing) -> Result<(), Error> {
        self.settle_from(target, None)
    }

    fn settle_from(&self, target: Standing, from: Option<BranchId>) -> Result<(), Error> {
        let branch = target.branch();
        let mut standing = self.standing.lock()?;
        if let Some(expected) = from
            && standing.branch() != expected
        {
            return Err(Error::HeadMoved { branch: expected });
        }
        if standing.branch() == branch {
            return Ok(());
        }
        *standing = target;
        standing.purpose = self.purpose();
        let wakes = self.moves.get().map(|window| window.publish(branch));
        drop(standing);
        if let Some(wakes) = wakes {
            wakes.notify();
        }
        Ok(())
    }

    fn head_token(&self) -> Result<BranchHead, Error> {
        self.core.require_open()?;
        let head = self.core.open_view(self.branch()?, self.reader(), None)?;
        let (token, _) = self
            .core
            .release_through(&head.view, || head.view.branch_head())?;
        Ok(token)
    }

    fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.core.require_open()?;
        let head = self.core.open_view(self.branch()?, self.reader(), None)?;
        self.core
            .release_through(&head.view, || head.view.branch_sharing())
    }

    fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.core.require_open()?;
        crate::read::PinnedCore::unrestricted_read(&self.core, self.branch()?, self.reader())
    }

    fn can(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.core
            .may(self.reader(), || self.branch(), ability, target)
    }
}
