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
mod prepared;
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

pub use approval::{Approval, PlanInput};
pub use blobs::BlobUpload;
pub use branches::SessionBranches;
pub use conflict::{Conflict, ConflictSeal, HistoryOperation, Resolution, ReviewTarget};
pub use landing::LandingOutcome;
pub use preview::Stage;
pub use refs::RefTransaction;
pub use review::ConflictReview;
pub use secrets::reveal_intent;
pub(crate) use shared::{changed_fields, PageRows, Point, SharedPage, Transition};
pub use signed::{SignedMergePlan, SignedMergePreparation, StagedSignedMerge};
pub use undo::SessionHistory;

pub(crate) use watches::{LiveId, Watches};

use crate::{
    home::{Core, Home, Standing},
    read::{Explained, Read, ReadHead, ReadRefusal},
    write::{Delivery, DeliverySlot, InstalledAction, Plan},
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
    publication: Option<Arc<DeliverySlot>>,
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
            publication: None,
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
            publication: None,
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
    /// Observe the first new publication on a scoped session handle. Replays
    /// publish nothing. The handle shares neither observation nor branch switches
    /// with concurrent callers.
    pub fn observe_publication<R, E>(
        &self,
        operation: impl FnOnce(&Self) -> Result<R, E>,
    ) -> Result<(R, Option<worth_home::Receipt>), E> {
        let (value, slot) = self.in_delivery_scope(operation)?;
        Ok((value, slot.published.get().cloned()))
    }

    /// The first publication or replay in `operation`.
    /// `None` means neither happened, e.g. an unkeyed action that changed nothing.
    pub fn observe_delivery<R, E>(
        &self,
        operation: impl FnOnce(&Self) -> Result<R, E>,
    ) -> Result<(R, Option<Delivery>), E> {
        let (value, slot) = self.in_delivery_scope(operation)?;
        Ok((value, slot.first.get().cloned()))
    }

    fn in_delivery_scope<R, E>(
        &self,
        operation: impl FnOnce(&Self) -> Result<R, E>,
    ) -> Result<(R, Arc<DeliverySlot>), E> {
        let slot = Arc::default();
        let scoped = Self {
            inner: self.inner.part(),
            resources: self.resources.clone(),
            program: PhantomData,
            gesture: None,
            publication: Some(Arc::clone(&slot)),
        };
        Ok((operation(&scoped)?, slot))
    }

    fn released<R>(&self, result: (R, Option<Delivery>)) -> R {
        crate::write::record_delivery(self.publication.as_deref(), result).0
    }

    /// Commit the action, deriving the key when it declares once_per.
    pub fn act<A: InstalledAction<P, Basis = worth_query_decl::lowering::Latest>>(
        &self,
        input: A,
    ) -> Result<A::Made, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let plan = Plan::installed::<P>(
            self.program().name(),
            self.current_branch()?,
            self.principal(),
            input,
            worth_home::RunBasis::Latest,
        )?;
        self.execute(&plan, None)
    }

    /// Reusing a key with identical input returns the original identities.
    pub fn act_keyed<A: InstalledAction<P, Basis = worth_query_decl::lowering::Latest>>(
        &self,
        key: crate::IdempotencyKey,
        input: A,
    ) -> Result<A::Made, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let plan = Plan::installed::<P>(
            self.program().name(),
            self.current_branch()?,
            self.principal(),
            input,
            worth_home::RunBasis::Latest,
        )?
        .keyed(key);
        self.execute(&plan, None)
    }

    pub fn execute<A: InstalledAction<P>>(
        &self,
        plan: &Plan<A>,
        proof: Option<&worth_authz::FreshAuthProof>,
    ) -> Result<A::Made, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        self.execute_checked(plan, proof, |_| Ok(()))
    }

    /// Check response encodability before publication. Receipt decoding is checked too.
    pub fn execute_checked<A: InstalledAction<P>, E: From<A::Refusal> + From<Error>>(
        &self,
        plan: &Plan<A>,
        proof: Option<&worth_authz::FreshAuthProof>,
        check: impl FnMut(&A::Made) -> Result<(), E>,
    ) -> Result<A::Made, E>
    where
        P: Declares<Action, A>,
    {
        self.commit_plan::<A, (), E>(plan, proof, None, check)
    }

    fn commit_plan<A: InstalledAction<P>, V, E: From<A::Refusal> + From<Error>>(
        &self,
        plan: &Plan<A>,
        proof: Option<&worth_authz::FreshAuthProof>,
        preparation: Option<crate::write::Preparation<'_, P, A, V, E>>,
        mut check: impl FnMut(&A::Made) -> Result<(), E>,
    ) -> Result<A::Made, E> {
        let target = (self.current_branch()?, self.reader());
        let request = plan.resolve(self.program().name(), target.0, target.1, proof)?;
        let (made, delivery) = crate::write::run_plan(
            &self.inner.core,
            self.resources_ref()?,
            target,
            request,
            preparation,
            &mut check,
            None,
        )?;
        if matches!(delivery, Some(Delivery::Replayed(_))) {
            check(&made)?;
        }
        Ok(self.released((made, delivery)))
    }

    /// Credentials are never staged in a keyed receipt.
    #[doc(hidden)]
    pub fn act_ephemeral<A: crate::EphemeralAction<P, Basis = worth_query_decl::lowering::Latest>>(
        &self,
        input: A,
    ) -> Result<A::Output, A::Refusal>
    where
        P: Declares<Action, A>,
    {
        let branch = self.current_branch()?;
        let resources = self.resources_ref()?;
        let plan = Plan::bind(
            self.program().name(),
            branch,
            self.principal(),
            input,
            worth_home::RunBasis::Latest,
        )?;
        let (answer, delivery) = crate::write::act(
            &self.inner.core,
            resources,
            (branch, self.inner.actor),
            plan.subject().into(),
            plan.intent(),
            &mut |draft| A::apply(draft, plan.input()?, resources),
            None,
        )?;
        Ok(self.released((answer, delivery)))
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
    pub fn read<Q: Read<P>>(&self, query: Q) -> Result<Q::Output, ReadRefusal> {
        self.pin()?.read(query)
    }

    /// Direct recorded dependencies, without transferring the answer.
    pub fn explain<Q: Read<P>>(
        &self,
        query: Q,
    ) -> Result<std::sync::Arc<worth_relational::RecordedReads>, ReadRefusal> {
        self.read_with_explain(query)
            .map(|answer| answer.dependencies)
    }
    /// Require an exact trace of the fields and relationships the function observed.
    pub fn read_with_explain<Q: Read<P>>(
        &self,
        query: Q,
    ) -> Result<Explained<Q::Output>, ReadRefusal> {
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
    pub fn batch(&self, batch: crate::Batch<P>) -> Result<Vec<EntityId>, Error> {
        batch
            .execute(
                &self.inner.core,
                self.resources_ref()?,
                (self.current_branch()?, self.reader()),
                self.principal(),
                None,
            )
            .map(|result| self.released(result))
    }
}
