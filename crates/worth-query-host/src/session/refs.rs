//! One publication on the branch captured when the builder opens.
use super::{review::MergeState, Approval, ConflictReview, SessionBranches};
use crate::{home::ApprovalReadiness, ApprovalDigest, BranchId, CommitId, Error, Receipt, Stamp};
use worth_exec::Work;
use worth_id::BranchMergePair;
use worth_query_decl::lowering::{
    Declares, Entity, GovernanceWritten, Permanent, Record, RefOrigin, WorthEntity, WorthRecord,
};
use worth_query_decl::{Ability, BranchProtection, EntityRef};
use worth_relational::Sharing;

/// A session-bound ref publication. Only publication can move the target,
/// install the tag and pin, or change the source's protection.
#[must_use]
pub struct RefTransaction<'s, P: worth_query_decl::lowering::ProgramScope> {
    pub(super) door: SessionBranches<'s, P>,
    pub(super) target: BranchId,
    pub(super) refs: worth_home::RefTransaction<'s>,
    pub(super) sharing: Vec<BranchId>,
}

impl<'s, P: worth_query_decl::WorthProgram> SessionBranches<'s, P> {
    /// Capture this session's target and principal for one atomic publication.
    pub fn ref_transaction(&self) -> Result<RefTransaction<'s, P>, Error> {
        let target = self.session.current_branch()?;
        let refs = self
            .session
            .inner
            .core
            .rel
            .ref_transaction(target, self.session.reader());
        Ok(RefTransaction {
            door: SessionBranches::new(self.session).governed(self.intent.clone(), self.proof),
            target,
            refs,
            sharing: Vec::new(),
        })
    }
}

impl<P: worth_query_decl::WorthProgram> RefTransaction<'_, P> {
    pub(crate) fn target_in_inner(&self, home: &crate::Home<P>) -> Option<BranchId> {
        std::sync::Arc::ptr_eq(&home.core, &self.door.session.inner.core).then_some(self.target)
    }

    /// Open a durable immutable branch under the program's name rules.
    pub fn pin(mut self, name: &str, origin: RefOrigin) -> Self {
        let policy = self.door.core().program.protection_for(name);
        self.refs = self.refs.pin(name, origin, policy);
        self
    }
    /// Set a slot on the target. None expects an empty visible slot.
    pub fn tag(mut self, slot: u32, expected: Option<CommitId>, origin: RefOrigin) -> Self {
        self.refs = self.refs.tag(slot, expected, origin);
        self
    }
    pub fn protect(self, branch: BranchId, protection: BranchProtection) -> Self {
        self.set_sharing_inner(branch, Sharing::Shared(protection))
    }
    pub(crate) fn set_sharing_inner(mut self, branch: BranchId, sharing: Sharing) -> Self {
        self.sharing.push(branch);
        self.refs = self.refs.set_sharing(branch, sharing);
        self
    }
    /// Close `source` atomically in the same publication that merges it into
    /// this transaction's target branch; checks `Delete` authority inside
    /// the merge's governance fence.
    pub fn close_merged_source(mut self, source: BranchId) -> Self {
        self.refs = self.refs.close_merged_source(source);
        self
    }

    /// Bind the origin history to this reviewed merge. The writer judges
    /// the actual merged rows before the disposition and closure escape.
    pub(crate) fn require_effect_question_inner(
        mut self,
        home: &crate::Home<P>,
        question: worth_relational::EffectQuestion,
        row: worth_query_decl::EntityId,
    ) -> Result<Self, Error> {
        if self.target_in_inner(home) != Some(question.origin) {
            return Err(Error::foreign_view());
        }
        let fence =
            home.govern_read(|g| crate::write::effect_fence(&home.core, g.tx, question, row))?;
        self.refs = self.refs.require_effect(fence);
        Ok(self)
    }

    /// Atomically read and update permanent keyed record `R` under `key` in
    /// the same WAL frame as this publication. Requires governance authority
    /// (`&Home<P>`) matching this session's exact open Home.
    pub fn with_governance_record<R: WorthRecord<Expiry = Permanent, Writer = GovernanceWritten>>(
        mut self,
        home: &crate::Home<P>,
        key: &R::Key,
        update: impl Fn(Option<R>, CommitId) -> Result<Option<R>, Error> + Send + Sync + 'static,
    ) -> Result<Self, Error>
    where
        P: Declares<Record, R>,
    {
        if !std::sync::Arc::ptr_eq(&home.core, &self.door.session.inner.core) {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::BranchName { exists: false },
            ));
        }
        let layout = home.core.lowered.home(R::ROW_NAME)?.clone();
        let encoded = R::encode_record_key(key)?;
        let hook = worth_query_runtime::governance_record_write(layout, &encoded, update)?;
        self.refs = self.refs.with_commit_write(hook);
        Ok(self)
    }
    /// Publish only if the newest stamp of `row` on the target is still `stamp`, as
    /// [`crate::ReadHead::stamp`](crate::ReadHead::stamp) answered it to this principal;
    /// `None` expects a row absent or hidden. The fence judges it on the root it publishes onto,
    /// before the landing: a mismatch refuses the landing and every edit with
    /// `ExpectationFailed`. A preview seals it in the digest unjudged.
    pub fn expect_stamp<E: WorthEntity>(mut self, row: EntityRef<E>, stamp: Option<Stamp>) -> Self
    where
        P: Declares<Entity, E>,
    {
        self.refs = self.refs.expect_stamp(row.id(), stamp);
        self
    }
    pub(super) fn enter(&self) -> Result<(), Error> {
        for branch in &self.sharing {
            if *branch != self.target {
                self.door.core().require_live(self.target)?;
            }
            self.door.require(*branch, Ability::Enter)?;
        }
        Ok(())
    }
    /// Publish against the captured head's branch without merging.
    pub fn preview_publication(
        &self,
    ) -> Result<(crate::ApprovalProposal, ApprovalReadiness), Error> {
        self.door.require_review(self.target, self.target)?;
        self.enter()?;
        let work = self.door.core().review_work();
        let (proposal, readiness) = self.refs.preview_publication(&self.door.intent, &work)?;
        Ok((
            crate::ApprovalProposal::new(proposal),
            ApprovalReadiness::new(readiness),
        ))
    }
    pub fn publish(self, expected: Option<ApprovalDigest>) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Enter)?;
        self.enter()?;
        Ok(self
            .refs
            .publish(&self.door.intent, expected, self.door.proof)?)
    }
}

impl<P: worth_query_decl::WorthProgram> RefTransaction<'_, P> {
    pub(super) fn check_binding(
        &self,
        state: &MergeState<P>,
    ) -> Result<(CommitId, CommitId), Error> {
        state.check(
            self.door.core().rel.home_id(),
            self.door.session.reader(),
            BranchMergePair {
                target: self.target,
                source: state.source()?,
            },
        )
    }

    pub(super) fn validate(
        &self,
        state: &MergeState<P>,
        work: &Work,
    ) -> Result<(CommitId, CommitId), Error> {
        let heads = self.check_binding(state)?;
        // Validate the transaction that issued the review. The original home
        // may have closed. evaluate seals the choices on this open home.
        self.refs
            .check_review(state.binding.origin.inner(), &self.door.intent, heads, work)?;
        Ok(heads)
    }

    /// Review the exact edits this builder will submit, on one disclosed root.
    pub fn review(&self, source: BranchId) -> Result<ConflictReview<P>, Error> {
        self.door.require_review(self.target, source)?;
        self.enter()?;
        let reader = self.door.session.reader();
        let choices = Default::default();
        let reviewed = self.refs.review_merge(
            source,
            &choices,
            reader.principal(),
            &self.door.intent,
            &self.door.core().review_work(),
        )?;
        let mut state = super::review::merge_review(
            &self.door.session.inner.core,
            reader,
            self.door.intent.clone(),
            &choices,
            Default::default(),
            reviewed,
        )?;
        state.signing = Some(self.signing());
        Ok(super::review::wrap_merge(state))
    }

    /// Recheck the review and apply pending choices on its exact heads.
    pub(super) fn evaluate(
        &self,
        review: &ConflictReview<P>,
        lander: worth_query_decl::EntityId,
    ) -> Result<MergeState<P>, Error> {
        let state = review.merge_state()?;
        let source = state.source()?;
        self.door.require_review(self.target, source)?;
        self.enter()?;
        let work = self.door.core().review_work();
        let heads = self.validate(state, &work)?;
        let reviewed =
            self.refs
                .review_merge(source, &state.choices, lander, &self.door.intent, &work)?;
        let next = super::review::merge_review(
            &self.door.session.inner.core,
            self.door.session.reader(),
            self.door.intent.clone(),
            &state.choices,
            state.prerequisites(),
            reviewed,
        )?;
        if next.heads()? != heads {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        Ok(next)
    }

    /// Publish a reviewed merge and all edits atomically. A stale plan
    /// refuses the entire transaction, including any governance writes.
    pub fn land(
        self,
        review: ConflictReview<P>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        let plan = self.evaluate(&review, self.door.session.principal())?;
        self.submit(&plan, approval)
    }

    pub(super) fn submit(
        self,
        state: &MergeState<P>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.publish_merge(
            state.source()?,
            super::merges::Plan {
                resolutions: state.choices.clone(),
                reviewed_heads: Some(state.heads()?),
                expected: Some(state.proposal()?.digest()),
                approval,
            },
        )
    }

    /// Publish without manual decisions, optionally requiring an approved digest.
    pub fn merge(
        self,
        source: BranchId,
        expected: Option<ApprovalDigest>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.publish_merge(
            source,
            super::merges::Plan {
                resolutions: Default::default(),
                reviewed_heads: None,
                expected,
                approval,
            },
        )
    }

    fn publish_merge(
        self,
        source: BranchId,
        plan: super::merges::Plan<'_>,
    ) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Merge)?;
        self.door.require(source, Ability::Enter)?;
        self.enter()?;
        super::merges::land(
            self.refs,
            self.door.core(),
            self.door.session.reader(),
            BranchMergePair {
                target: self.target,
                source,
            },
            (self.door.intent.clone(), self.door.proof),
            plan,
        )
    }
}
