//! One publication on the branch captured when the builder opens.
use super::{Approval, SessionBranches};
use crate::{ApprovalDigest, BranchId, CommitId, Error, MergeReview, Receipt, Sharing, Stamp};
use worth_exec::Work;
use worth_id::BranchMergePair;
use worth_query_decl::lowering::{Declares, Entity, Record, RefOrigin, WorthEntity, WorthRecord};
use worth_query_decl::{lowering::Permanent, Ability, BranchProtection, EntityRef};

/// A session-bound ref publication. Preview the exact edits before
/// [`Self::plan_signed_merge`]. Only publication can move the target,
/// install the tag and pin, or change the source's protection.
#[must_use]
pub struct RefTransaction<'s, P> {
    pub(super) door: SessionBranches<'s, P>,
    pub(super) target: BranchId,
    pub(super) refs: worth_home::RefTransaction<'s>,
    sharing: Vec<BranchId>,
}

impl<'s, P: worth_query_decl::WorthProgram> SessionBranches<'s, P> {
    /// Capture this session's target and principal for one atomic publication.
    pub fn ref_transaction(&self) -> Result<RefTransaction<'s, P>, Error> {
        let target = self.session.branch()?;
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
    /// The captured destination, only for the same open of the home.
    pub fn target_in(&self, home: &crate::Home<P>) -> Option<BranchId> {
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
        self.set_sharing(branch, Sharing::Shared(protection))
    }
    pub fn set_sharing(mut self, branch: BranchId, sharing: Sharing) -> Self {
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
    pub fn require_effect_question(
        mut self,
        home: &crate::Home<P>,
        question: crate::EffectQuestion,
        row: worth_query_decl::EntityId,
    ) -> Result<Self, Error> {
        if self.target_in(home) != Some(question.origin) {
            return Err(Error::ForeignView);
        }
        let fence = home.govern_read(|g| home.core.effect_fence(g.tx, question, row))?;
        self.refs = self.refs.require_effect(fence);
        Ok(self)
    }

    /// Atomically read and update permanent keyed record `R` under `key` in
    /// the same WAL frame as this publication. Requires governance authority
    /// (`&Home<P>`) matching this session's exact open Home.
    pub fn with_governance_record<R: WorthRecord<Expiry = Permanent>>(
        mut self,
        home: &crate::Home<P>,
        key: &R::Key,
        update: impl Fn(Option<R>, CommitId) -> Result<Option<R>, Error> + Send + Sync + 'static,
    ) -> Result<Self, Error>
    where
        P: Declares<Record, R>,
    {
        if !std::sync::Arc::ptr_eq(&home.core, &self.door.session.inner.core) {
            return Err(Error::BranchName { exists: false });
        }
        let layout = home.core.lowered.home(R::ROW_NAME)?.clone();
        let encoded = R::encode_record_key(key)?;
        let hook = crate::home::governance_record_write(layout, &encoded, update)?;
        self.refs = self.refs.with_commit_write(hook);
        Ok(self)
    }
    /// Publish only if the newest stamp of `row` on the target is still `stamp`, as
    /// [`crate::SnapshotRead::stamp`](crate::SnapshotRead::stamp) answered it to this principal;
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
    ) -> Result<(crate::ApprovalProposal, crate::ApprovalReadiness), Error> {
        self.door.require_review(self.target, self.target)?;
        self.enter()?;
        let work = self.door.core().review_work();
        Ok(self.refs.preview_publication(&self.door.intent, &work)?)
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
        review: &MergeReview<P>,
    ) -> Result<(CommitId, CommitId), Error> {
        review.check(
            self.door.core().rel.home_id(),
            self.door.session.reader(),
            BranchMergePair {
                target: self.target,
                source: review.source()?,
            },
        )
    }

    pub(super) fn validate(
        &self,
        review: &MergeReview<P>,
        work: &Work,
    ) -> Result<(CommitId, CommitId), Error> {
        let heads = self.check_binding(review)?;
        self.refs
            .check_review(review.proposal(), &self.door.intent, heads, work)?;
        Ok(heads)
    }

    /// Review the exact edits this builder will submit, on one disclosed root.
    pub fn review(&self, source: BranchId) -> Result<MergeReview<P>, Error> {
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
        super::review::review(
            &self.door.session.inner.core,
            reader,
            &choices,
            Default::default(),
            reviewed,
        )
    }

    /// Recheck the review and apply pending choices on its exact heads.
    pub(super) fn evaluate(
        &self,
        review: &MergeReview<P>,
        lander: worth_query_decl::EntityId,
    ) -> Result<MergeReview<P>, Error> {
        let source = review.source()?;
        self.door.require_review(self.target, source)?;
        self.enter()?;
        let work = self.door.core().review_work();
        let heads = self.validate(review, &work)?;
        let reviewed =
            self.refs
                .review_merge(source, &review.choices, lander, &self.door.intent, &work)?;
        let next = super::review::review(
            &self.door.session.inner.core,
            self.door.session.reader(),
            &review.choices,
            review.prerequisites(),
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
        review: MergeReview<P>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        let plan = self.evaluate(&review, self.door.session.principal())?;
        self.submit(&plan, approval)
    }

    pub(super) fn submit(
        self,
        review: &MergeReview<P>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.publish_merge(
            review.source()?,
            super::merges::Plan {
                resolutions: review.choices.clone(),
                reviewed_heads: Some(review.heads()?),
                expected: Some(review.digest()),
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

impl<P: worth_query_decl::WorthProgram> crate::Home<P> {
    /// Deletes exact `branch` as `session` on this open Home, failing if
    /// `session` belongs to another Home or lacks `Delete` on `branch`.
    #[inline]
    pub fn delete_branch_by_id(
        &self,
        session: &crate::Session<P>,
        branch: BranchId,
    ) -> Result<Receipt, Error> {
        self.core.delete_branch_by_id(&session.inner, branch)
    }

    /// Deletes exact `branch` as `session` on this open Home and updates
    /// permanent keyed record `R` under `key` in the same atomic WAL frame.
    #[inline]
    pub fn delete_branch_with_record<R: WorthRecord<Expiry = Permanent>>(
        &self,
        session: &crate::Session<P>,
        branch: BranchId,
        key: &R::Key,
        update: impl Fn(Option<R>) -> Result<Option<R>, Error> + Send + Sync + 'static,
    ) -> Result<Receipt, Error>
    where
        P: Declares<Record, R>,
    {
        self.core
            .delete_branch_with_record::<R>(&session.inner, branch, key, update)
    }
}

impl crate::home::Core {
    fn delete_branch_by_id(
        self: &std::sync::Arc<Self>,
        session: &crate::session::SessionCore,
        branch: BranchId,
    ) -> Result<Receipt, Error> {
        if !std::sync::Arc::ptr_eq(self, &session.core) {
            return Err(Error::BranchName { exists: false });
        }
        session.require_branch(branch, Ability::Delete)?;
        Ok(self.rel.delete_branch(
            branch,
            Some(session.principal()),
            worth_home::DeleteNote::Held,
        )?)
    }

    fn delete_branch_with_record<R: WorthRecord<Expiry = Permanent>>(
        self: &std::sync::Arc<Self>,
        session: &crate::session::SessionCore,
        branch: BranchId,
        key: &R::Key,
        update: impl Fn(Option<R>) -> Result<Option<R>, Error> + Send + Sync + 'static,
    ) -> Result<Receipt, Error> {
        if !std::sync::Arc::ptr_eq(self, &session.core) {
            return Err(Error::BranchName { exists: false });
        }
        session.require_branch(branch, Ability::Delete)?;
        let layout = self.lowered.home(R::ROW_NAME)?.clone();
        let encoded = R::encode_record_key(key)?;
        let hook =
            crate::home::governance_record_write(layout, &encoded, move |cur, _| update(cur))?;
        Ok(self.rel.delete_branch_with_writes(
            branch,
            Some(session.principal()),
            worth_home::DeleteNote::Held,
            hook,
        )?)
    }
}
