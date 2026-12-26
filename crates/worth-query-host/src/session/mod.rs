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
use worth_query_decl::{Action, Declares, WorthAction};
use worth_relational::{ExpectedHeadToken, ExpectedSharingToken, Reader, MAIN};

pub use approval::{ActionPlan, Approval};
pub use attributed::{FieldConflict, LandedEdge, LandedRow};
pub use blobs::SessionBlobs;
pub use branches::SessionBranches;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, EdgeChange, RowChange};
pub use governance::DelegatedGovernance;
pub use landing::{LandingOutcome, LandingRequest};
pub use log::{CommitLogPage, CommitRecord};
pub use refs::RefTransaction;
pub use resolutions::{LifecycleConflict, MergeConflict, MergeResolutions};
pub use revert::{InspectedRevert, RevertReview, RevertSide};
pub use review::MergeReview;
pub use secrets::{reveal_intent, SessionSecrets};
pub(crate) use shared::{changed_fields, PageRows, Point, SharedPage, Transition};
pub use tags::TagChange;
pub use undo::SessionUndo;
pub use watches::LiveId;
pub(crate) use watches::Watches;

use crate::{
    home::{Core, Home, InspectionRevision, Standing},
    lifecycle::FrontDoorOp,
    read::PinnedSnapshot,
    write::{Acted, Draft, Run},
    Error,
};

/// One principal's session on a home of program `P`.
/// Reviewers call [`Self::inspect_signed_merge`] before voting. The original
/// publisher prepares and consumes the stage. After losing a reply, use
/// [`Self::signed_merge_status`] with the original ticket and digest.
pub struct Session<P> {
    pub(crate) core: Arc<Core>,
    _hold: SessionHold,
    actor: Reader,
    standing: Arc<Mutex<Standing>>,
    moves: std::sync::OnceLock<worth_signal::SharedWindow<BranchId>>,
    pub(crate) watches: Arc<Mutex<Watches>>,
    program: PhantomData<fn() -> P>,
}

impl<P> Home<P> {
    /// Read the selected journal and the earliest access boundary of
    /// every branch name the inspector can display.
    pub fn inspection_revision(&self, session: &Session<P>) -> Result<InspectionRevision, Error> {
        if !std::sync::Arc::ptr_eq(&self.core, &session.core) {
            return Err(Error::ForeignView);
        }
        self.core.admit(FrontDoorOp::Read)?;
        let branch = session.branch()?;
        let view = self.core.open_view(branch, session.reader(), None)?;
        self.core.admit(FrontDoorOp::Branches)?;
        let (catalog, until) = worth_home::HomeRecords::inspection_catalog(&view.view)?;
        Ok(InspectionRevision {
            catalog,
            branch,
            head: view.view.commit(),
            access: view.posture,
            until,
        })
    }
    /// A session acting and reading as `principal` on the main branch.
    /// Every read and write it makes is authorized for `principal` alone.
    pub fn session(&self, principal: EntityId) -> Result<Session<P>, Error> {
        self.core.admit(FrontDoorOp::OpenSession)?;
        let hold = self.core.rel.hold_session()?;
        Ok(Session {
            watches: Arc::default(),
            standing: Arc::new(Mutex::new(Standing::on(&self.core, MAIN))),
            moves: std::sync::OnceLock::new(),
            core: self.core.clone(),
            _hold: hold,
            actor: Reader::new(principal),
            program: PhantomData,
        })
    }
}

impl<P> Session<P> {
    /// The principal this session reads and acts as.
    pub fn principal(&self) -> EntityId {
        self.actor.principal()
    }
    /// The same session acting for `purpose`. An allow grant or path rule bound to a purpose
    /// opens only while the session acts for it, and never a right to change a row, a head or a
    /// protection: those are judged for no purpose, as is a domain ability an action requires. A deny
    /// binds whatever the purpose. Every read, gate, aggregate, stream and watch the session
    /// opens from now on, its writes' own reads among them, is disclosed and fenced for that
    /// purpose. Handles opened before stay bound to the purpose they were disclosed for.
    #[must_use]
    pub fn with_purpose(mut self, purpose: Option<PurposeId>) -> Self {
        self.actor = self.actor.for_purpose(purpose);
        self
    }
    /// The purpose this session acts for, if any.
    pub fn purpose(&self) -> Option<PurposeId> {
        self.actor.purpose()
    }
    /// The principal acting for the session's purpose: who every read and
    /// write of the session is authorized for.
    pub(crate) fn reader(&self) -> Reader {
        self.actor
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
        Ok(self.core.try_open_view(branch, self.actor, None)?.is_some())
    }
    /// Where the session stands, for a live handle to follow it onto the branch it switches to;
    /// once the session is gone, the handle stays on the branch it stood on last.
    pub(crate) fn standing(&self) -> Weak<Mutex<Standing>> {
        Arc::downgrade(&self.standing)
    }
    /// Follow this session's selection even when neither branch is edited.
    pub fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.moves
            .get_or_init(|| worth_signal::SharedWindow::new(std::num::NonZeroUsize::MIN))
            .cursor()
    }
    /// A cursor follows a specific session, even among identical audiences.
    pub fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.moves.get().is_some_and(|window| window.owns(moves))
    }
    /// Moves the session to where `target` already stands, so the branch
    /// cannot be retired on the way.
    pub(crate) fn settle(&self, target: Standing) -> Result<(), Error> {
        let branch = target.branch();
        let mut standing = self.standing.lock()?;
        if standing.branch() == branch {
            return Ok(());
        }
        *standing = target;
        let wakes = self.moves.get().map(|window| window.publish(branch));
        drop(standing);
        if let Some(wakes) = wakes {
            wakes.notify();
        }
        Ok(())
    }
    /// The one write door: runs declared action `A` on `subject` on the session's branch,
    /// writing through `write` only what `A` declares. `A` is admitted first: refused on a
    /// speculative branch when it sends an external effect, and with the fresh `proof` it
    /// demands (issued for [`action_intent`](crate::action_intent)) spent in its own commit.
    /// `run` says whether the call commits anew ([`Run::Fresh`]) or at most once per idempotency
    /// key ([`Run::Keyed`]); a commit another landed before reruns `write` on the new head only
    /// when that commit moved a row `write` read. [`Draft::expect_head`] disables rebasing and
    /// retry for that attempt.
    pub fn act<A: WorthAction, R>(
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
    pub fn try_act<A: WorthAction, R, E: From<Error>>(
        &self,
        run: Run,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.actor);
        crate::write::act(&self.core, target, (subject, proof), None, run, write, None)
    }
    /// The current head and movement generation for a conditional action.
    /// Includes previews. Use [`Self::durable_expected_head`] for sign-off.
    pub fn expected_head(&self) -> Result<ExpectedHeadToken, Error> {
        self.core.admit(FrontDoorOp::Read)?;
        let head = self.core.open_view(self.branch()?, self.reader(), None)?;
        let (token, _) = self
            .core
            .release_through(&head.view, || head.view.branch_head())?;
        Ok(token)
    }
    /// Who the session's branch is shared with now, for
    /// [`SessionBranches::delete_expected`]. The session's own commits leave
    /// it standing; any grant on the branch made or revoked since does not.
    pub fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.core.admit(FrontDoorOp::Read)?;
        let head = self.core.open_view(self.branch()?, self.reader(), None)?;
        self.core
            .release_through(&head.view, || head.view.branch_sharing())
    }
    /// Runs one fresh action only at the supplied head. A concurrent move
    /// returns [`Error::HeadMoved`] without rebasing or retrying the draft.
    pub fn act_expected<A: WorthAction, R>(
        &self,
        expected: ExpectedHeadToken,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<Action, A>,
    {
        self.try_act_expected(expected, subject, proof, write)
    }
    /// [`Self::act_expected`] with the application's own refusal type.
    pub fn try_act_expected<A: WorthAction, R, E: From<Error>>(
        &self,
        expected: ExpectedHeadToken,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        P: Declares<Action, A>,
    {
        self.try_act(Run::Fresh, subject, proof, |draft| {
            draft.expect_head(&expected)?;
            write(draft)
        })
    }
    /// The one read door: pins the session's branch head as the principal observes it. Every
    /// typed read is a [`PinnedSnapshot`]'s, answered from the one commit it pinned.
    pub fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, self.branch()?, self.reader())
    }
    /// [Unrestricted read disclosure](PinnedSnapshot::has_unrestricted_read_disclosure)
    /// on this session's current branch. A principal unable to enter answers false.
    pub fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.core.admit(FrontDoorOp::Read)?;
        PinnedSnapshot::<P>::unrestricted_read(&self.core, self.branch()?, self.reader())
    }
    /// Pins `branch`'s head as the principal observes it, leaving the session where it stands:
    /// [`Session::pin`] of another branch, admitted as [`SessionBranches::switch`] admits a move
    /// there. A branch the principal may not enter refuses exactly as one the home does not
    /// hold.
    pub fn pin_branch(&self, branch: BranchId) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, branch, self.reader())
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
    pub fn can(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.core.admit(FrontDoorOp::Read)?;
        let reading = matches!(
            ability,
            Ability::Read
                | Ability::ReadSensitive
                | Ability::Reveal
                | Ability::Enter
                | Ability::Custom(_)
        );
        let branch = match target {
            GrantTarget::Branch(branch) => branch,
            GrantTarget::Entity(_) | GrantTarget::Scope(_) => self.branch()?,
        };
        let found = match (ability, target) {
            // The delete door finds the branch as the session reads.
            (Ability::Delete, GrantTarget::Branch(_)) => self.readable(branch)?,
            _ => true,
        };
        // Only a fork that names its protection is made for a purpose.
        let actor = match ability == Ability::Fork {
            true => Reader::new(self.principal()),
            false => self.reader(),
        };
        Ok(found && self.core.may((branch, actor), (ability, target), reading)?)
    }
    /// Pins `commit` of the session's branch history as the principal may observe it now: what
    /// [`Session::pin`] would have pinned had it been taken there, disclosed under the authority
    /// that stands today. A commit not in the branch's history refuses.
    pub fn pin_at(&self, commit: CommitId) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::at(&self.core, self.branch()?, self.reader(), commit)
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
    /// The grants and memberships the principal changes on its own authority: delegating what it
    /// holds, revoking what it protects or delegated, and managing the groups it protects.
    pub fn governance(&self) -> DelegatedGovernance<'_, P> {
        DelegatedGovernance::new(self)
    }
}
